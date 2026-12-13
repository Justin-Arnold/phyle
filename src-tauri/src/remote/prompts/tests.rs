use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::*;

/// Prompts that keep what they show.
fn prompts(limit: Duration, quiet_after: Duration) -> (Arc<Prompts>, Arc<Mutex<Vec<Shown>>>) {
    let shown = Arc::new(Mutex::new(Vec::new()));
    let kept = shown.clone();
    let prompts = Prompts::with_limits(limit, quiet_after, move |seen| {
        kept.lock().unwrap().push(seen)
    });
    (Arc::new(prompts), shown)
}

fn code() -> Questions {
    Questions {
        name: String::new(),
        instruction: "Open your authenticator.".to_string(),
        prompts: vec![Question {
            text: "Verification code: ".to_string(),
            echo: false,
        }],
    }
}

/// The requests asked and not yet closed.
fn open(shown: &Mutex<Vec<Shown>>) -> Vec<u32> {
    let shown = shown.lock().unwrap();
    let mut open = Vec::new();
    for seen in shown.iter() {
        match seen {
            Shown::Asked(prompt) => open.push(prompt.request),
            Shown::Closed(closed) => open.retain(|request| *request != closed.request),
        }
    }
    open
}

/// Lets spawned tasks run up to their next wait.
async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn questions_go_to_the_window_and_the_answers_come_back() {
    let (prompts, shown) = prompts(ANSWER_LIMIT, QUIET_AFTER);
    let asking = tokio::spawn({
        let prompts = prompts.clone();
        async move { prompts.ask("agents", code()).await }
    });
    settle().await;

    let [request] = open(&shown)[..] else {
        panic!("one prompt: {:?}", shown.lock().unwrap());
    };
    let Shown::Asked(prompt) = shown.lock().unwrap()[0].clone() else {
        unreachable!()
    };
    assert_eq!(prompt.id, "agents");
    assert_eq!(prompt.instruction, "Open your authenticator.");
    assert_eq!(prompt.prompts[0].text, "Verification code: ");

    assert!(prompts.answer(request, Some(vec!["123456".to_string()])));
    assert_eq!(asking.await.unwrap(), Ok(vec!["123456".to_string()]));
    assert!(open(&shown).is_empty(), "the prompt closes");
    assert!(!prompts.answer(request, None), "nothing waits any more");
}

#[tokio::test(start_paused = true)]
async fn a_cancel_holds_off_asking_again_until_signing_in_on_purpose() {
    let (prompts, shown) = prompts(ANSWER_LIMIT, QUIET_AFTER);
    let asking = tokio::spawn({
        let prompts = prompts.clone();
        async move { prompts.ask("agents", code()).await }
    });
    settle().await;
    let request = open(&shown)[0];
    assert!(prompts.answer(request, None));
    assert_eq!(asking.await.unwrap(), Err(Unanswered::Cancelled));

    // Work queued behind it fails at once, without asking.
    assert_eq!(
        prompts.ask("agents", code()).await,
        Err(Unanswered::Cancelled)
    );
    assert_eq!(shown.lock().unwrap().len(), 2, "asked once, closed once");

    // Another remote still asks.
    let other = tokio::spawn({
        let prompts = prompts.clone();
        async move { prompts.ask("nas", code()).await }
    });
    settle().await;
    assert_eq!(open(&shown).len(), 1);
    other.abort();
    settle().await;

    // Signing in on purpose asks again, and so does waiting.
    prompts.allow("agents");
    let again = tokio::spawn({
        let prompts = prompts.clone();
        async move { prompts.ask("agents", code()).await }
    });
    settle().await;
    let request = open(&shown)[0];
    prompts.answer(request, Some(vec!["1".to_string()]));
    assert!(again.await.unwrap().is_ok());
}

#[tokio::test(start_paused = true)]
async fn unanswered_questions_time_out_and_hold_off_for_a_while() {
    let (prompts, shown) = prompts(Duration::from_secs(90), Duration::from_secs(30));
    assert_eq!(
        prompts.ask("agents", code()).await,
        Err(Unanswered::TimedOut)
    );
    assert!(open(&shown).is_empty(), "the prompt closes");
    assert_eq!(
        prompts.ask("agents", code()).await,
        Err(Unanswered::Cancelled)
    );

    tokio::time::advance(Duration::from_secs(31)).await;
    let asking = tokio::spawn({
        let prompts = prompts.clone();
        async move { prompts.ask("agents", code()).await }
    });
    settle().await;
    assert_eq!(
        open(&shown).len(),
        1,
        "asks again once the hold-off is over"
    );
    asking.abort();
}

#[tokio::test(start_paused = true)]
async fn a_remote_asks_one_round_at_a_time_and_a_dropped_login_withdraws_its_questions() {
    let (prompts, shown) = prompts(ANSWER_LIMIT, QUIET_AFTER);
    let first = tokio::spawn({
        let prompts = prompts.clone();
        async move { prompts.ask("agents", code()).await }
    });
    let second = tokio::spawn({
        let prompts = prompts.clone();
        async move { prompts.ask("agents", code()).await }
    });
    settle().await;
    let [request] = open(&shown)[..] else {
        panic!("one prompt at a time");
    };

    // The server hung up on the first login.
    first.abort();
    settle().await;
    assert!(!prompts.answer(request, Some(vec!["late".to_string()])));
    let [next] = open(&shown)[..] else {
        panic!("the second's turn");
    };
    assert_ne!(next, request);
    prompts.answer(next, Some(vec!["2".to_string()]));
    assert_eq!(second.await.unwrap(), Ok(vec!["2".to_string()]));
}
