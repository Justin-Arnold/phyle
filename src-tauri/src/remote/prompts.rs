//! What SFTP servers ask at a login beyond the saved sign-in, such as a
//! second-factor code, put to the person in the window.
//!
//! Each round of questions goes to the window as a [`RemotePrompt`] and
//! waits for [`Prompts::answer`]. A remote asks one round at a time. Answers
//! are handed to the login and never kept.
//!
//! Questions that go unanswered, cancelled or left until [`ANSWER_LIMIT`],
//! keep that remote's logins from asking again for [`QUIET_AFTER`], so work
//! queued behind a cancelled login fails rather than asking over and over.
//! Signing in on purpose ([`Asker::allow`]) asks again at once.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use serde::Serialize;
use tokio::sync::oneshot;
use tokio::time::Instant;

use crate::provider::prompt::{Asker, Question, Questions, Unanswered};

/// How long the person has to answer: inside the 120 seconds OpenSSH waits
/// for a login (`LoginGraceTime`).
pub const ANSWER_LIMIT: Duration = Duration::from_secs(90);

/// How long a remote's logins don't ask again after questions went
/// unanswered.
pub const QUIET_AFTER: Duration = Duration::from_secs(30);

/// Questions for the person, from a remote's server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemotePrompt {
    /// Which questions these are, for the answer.
    pub request: u32,
    /// The remote signing in.
    pub id: String,
    /// What the server calls this round, often nothing.
    pub name: String,
    /// What the server says to do, often nothing.
    pub instruction: String,
    pub prompts: Vec<Question>,
}

/// Questions withdrawn, as the login stopped waiting for them: answered,
/// timed out, or given up by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemotePromptClosed {
    pub request: u32,
}

/// What the window is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Shown {
    Asked(RemotePrompt),
    Closed(RemotePromptClosed),
}

type Show = dyn Fn(Shown) + Send + Sync;

/// The questions waiting for the person.
pub struct Prompts {
    show: Box<Show>,
    limit: Duration,
    quiet_after: Duration,
    next: AtomicU32,
    waiting: Mutex<HashMap<u32, oneshot::Sender<Vec<String>>>>,
    /// When each remote's last questions went unanswered.
    unanswered: Mutex<HashMap<String, Instant>>,
    /// Each remote's turn to ask, so it asks one round at a time.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Prompts {
    /// Questions shown by `show`.
    pub fn new(show: impl Fn(Shown) + Send + Sync + 'static) -> Self {
        Self::with_limits(ANSWER_LIMIT, QUIET_AFTER, show)
    }

    pub fn with_limits(
        limit: Duration,
        quiet_after: Duration,
        show: impl Fn(Shown) + Send + Sync + 'static,
    ) -> Self {
        Self {
            show: Box::new(show),
            limit,
            quiet_after,
            next: AtomicU32::new(1),
            waiting: Mutex::default(),
            unanswered: Mutex::default(),
            turns: Mutex::default(),
        }
    }

    /// Gives the person's `answers` to the questions `request`, or cancels
    /// them with `None`. False when nothing waits for them any more.
    pub fn answer(&self, request: u32, answers: Option<Vec<String>>) -> bool {
        let Some(sender) = lock(&self.waiting).remove(&request) else {
            return false;
        };
        match answers {
            Some(answers) => sender.send(answers).is_ok(),
            // Dropping the sender cancels.
            None => true,
        }
    }

    fn held_off(&self, id: &str) -> bool {
        lock(&self.unanswered)
            .get(id)
            .is_some_and(|when| when.elapsed() < self.quiet_after)
    }

    fn turn(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.turns).entry(id.to_string()).or_default().clone()
    }
}

#[async_trait]
impl Asker for Prompts {
    async fn ask(&self, id: &str, questions: Questions) -> Result<Vec<String>, Unanswered> {
        if self.held_off(id) {
            return Err(Unanswered::Cancelled);
        }
        let turn = self.turn(id);
        let _turn = turn.lock().await;
        if self.held_off(id) {
            return Err(Unanswered::Cancelled);
        }

        let request = self.next.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        lock(&self.waiting).insert(request, sender);
        // Withdraws the questions however this ends, the login dropping it
        // included.
        let _withdraw = Withdraw {
            prompts: self,
            request,
        };
        (self.show)(Shown::Asked(RemotePrompt {
            request,
            id: id.to_string(),
            name: questions.name,
            instruction: questions.instruction,
            prompts: questions.prompts,
        }));

        let answered = tokio::time::timeout(self.limit, receiver).await;
        let unanswered = match answered {
            Ok(Ok(answers)) => {
                self.allow(id);
                return Ok(answers);
            }
            Ok(Err(_)) => Unanswered::Cancelled,
            Err(_) => Unanswered::TimedOut,
        };
        lock(&self.unanswered).insert(id.to_string(), Instant::now());
        Err(unanswered)
    }

    fn allow(&self, id: &str) {
        lock(&self.unanswered).remove(id);
    }
}

struct Withdraw<'a> {
    prompts: &'a Prompts,
    request: u32,
}

impl Drop for Withdraw<'_> {
    fn drop(&mut self) {
        lock(&self.prompts.waiting).remove(&self.request);
        (self.prompts.show)(Shown::Closed(RemotePromptClosed {
            request: self.request,
        }));
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
