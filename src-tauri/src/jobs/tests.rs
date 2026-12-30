use super::*;
use std::future::Future;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;

const STILL_WAITING: Duration = Duration::from_millis(400);
const WAKE_LIMIT: Duration = Duration::from_secs(5);

fn job(jobs: &Jobs, id: &str) -> JobCtx {
    JobCtx::detached(jobs.clone(), Some(id.to_string()))
}

fn checkpoint_in_thread(job: &JobCtx, path: Option<&str>) -> mpsc::Receiver<Result<()>> {
    let (sender, receiver) = mpsc::channel();
    let job = job.clone();
    let path = path.map(PathBuf::from);
    thread::spawn(move || {
        let _ = sender.send(job.checkpoint(path.as_deref()));
    });
    receiver
}

fn still_waiting(receiver: &mpsc::Receiver<Result<()>>) {
    assert_eq!(
        receiver.recv_timeout(STILL_WAITING).err(),
        Some(mpsc::RecvTimeoutError::Timeout),
        "the checkpoint waits while paused"
    );
}

/// Waits until a watcher sees `wanted`, or fails after [`WAKE_LIMIT`].
fn seen_parked(control: &Control, wanted: bool) {
    let deadline = Instant::now() + WAKE_LIMIT;
    while control.is_parked() != wanted {
        assert!(Instant::now() < deadline, "parked never became {wanted}");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_cancel_sent_before_the_job_starts_still_stops_it() {
    let jobs = Jobs::default();
    jobs.cancel("job-1");

    let error = job(&jobs, "job-1")
        .checkpoint(Some(Path::new("/srv/item")))
        .expect_err("the early cancel is still in effect");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.message, "The file operation was cancelled.");
    assert_eq!(error.path.as_deref(), Some("/srv/item"));
    assert!(error.batch.is_none());
}

#[test]
fn a_pause_sent_before_the_job_starts_pauses_it() {
    let jobs = Jobs::default();
    jobs.pause("job-1");

    let job = job(&jobs, "job-1");

    assert_eq!(
        job.control().map(|control| control.signal()),
        Some(Signal::Pause)
    );
}

#[test]
fn an_early_request_is_forgotten_after_a_while() {
    let jobs = Jobs::keeping_early(Duration::from_millis(50));
    jobs.cancel("job-1");
    assert_eq!(jobs.early("job-1"), Some(Signal::Cancel));

    thread::sleep(Duration::from_millis(80));

    assert_eq!(jobs.early("job-1"), None);
    assert!(job(&jobs, "job-1").checkpoint(None).is_ok());
}

#[test]
fn an_early_resume_lifts_an_early_pause_but_not_an_early_cancel() {
    let jobs = Jobs::default();
    jobs.pause("job-1");
    jobs.resume("job-1");
    jobs.cancel("job-2");
    jobs.resume("job-2");
    jobs.pause("job-2");

    assert_eq!(jobs.early("job-1"), None);
    assert_eq!(jobs.early("job-2"), Some(Signal::Cancel));
}

#[test]
fn a_running_job_takes_requests_directly_and_leaves_nothing_early() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");

    jobs.pause("job-1");

    assert_eq!(jobs.early("job-1"), None);
    assert_eq!(
        job.control().map(|control| control.signal()),
        Some(Signal::Pause)
    );
}

#[test]
fn a_cancelled_checkpoint_without_a_path_has_no_path() {
    let jobs = Jobs::default();
    jobs.cancel("job-1");

    let error = job(&jobs, "job-1").checkpoint(None).expect_err("cancelled");

    assert_eq!(error.path, None);
}

#[test]
fn a_job_without_an_id_never_stops() {
    let jobs = Jobs::default();
    jobs.cancel("");
    jobs.pause("");
    let job = JobCtx::detached(jobs, None);

    assert!(job.control().is_none());
    assert!(job.checkpoint(None).is_ok());
    assert!(job.check(None).is_ok());
    assert!(!job.cancelling());
    assert!(!job.should_stop());
}

#[test]
fn cancelling_one_job_leaves_other_jobs_running() {
    let jobs = Jobs::default();
    let other = job(&jobs, "job-2");
    jobs.cancel("job-1");

    assert!(other.checkpoint(None).is_ok());
    assert!(!other.cancelling());
}

#[test]
fn clones_of_the_registry_share_their_jobs() {
    let jobs = Jobs::default();
    let clone = jobs.clone();
    let job = job(&jobs, "job-1");

    clone.cancel("job-1");

    assert!(job.cancelling());
    assert!(clone.control("job-1").is_some());
}

#[test]
fn a_paused_job_blocks_at_the_checkpoint_until_it_is_resumed() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    jobs.pause("job-1");

    let receiver = checkpoint_in_thread(&job, None);
    still_waiting(&receiver);

    jobs.resume("job-1");
    let result = receiver
        .recv_timeout(WAKE_LIMIT)
        .expect("the checkpoint returns after resume");
    assert!(result.is_ok());
}

#[test]
fn cancelling_a_paused_job_wakes_the_checkpoint_with_the_cancellation_error() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    jobs.pause("job-1");

    let receiver = checkpoint_in_thread(&job, Some("/srv/paused"));
    still_waiting(&receiver);

    jobs.cancel("job-1");
    let error = receiver
        .recv_timeout(WAKE_LIMIT)
        .expect("the checkpoint returns after cancel")
        .expect_err("the job was cancelled");
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.path.as_deref(), Some("/srv/paused"));
}

#[test]
fn a_job_that_is_both_paused_and_cancelled_stops_at_once() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    jobs.pause("job-1");
    jobs.cancel("job-1");

    let receiver = checkpoint_in_thread(&job, None);

    let result = receiver
        .recv_timeout(WAKE_LIMIT)
        .expect("the checkpoint does not wait");
    assert_eq!(result.expect_err("cancelled").kind, ErrorKind::Cancelled);
}

#[test]
fn resuming_a_job_does_not_clear_its_cancel() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    jobs.cancel("job-1");
    jobs.resume("job-1");

    assert!(job.cancelling());
    assert!(job.checkpoint(None).is_err());
}

#[test]
fn a_finished_job_leaves_the_registry_when_its_last_context_drops() {
    let jobs = Jobs::default();
    let first = job(&jobs, "job-1");
    let clone = first.clone();
    let second = job(&jobs, "job-1");

    drop(first);
    drop(clone);
    assert!(
        jobs.control("job-1").is_some(),
        "a second attachment holds it"
    );

    drop(second);
    assert!(jobs.control("job-1").is_none());
}

#[test]
fn a_finished_job_id_runs_clean_again() {
    let jobs = Jobs::default();
    let first = job(&jobs, "job-1");
    jobs.pause("job-1");
    drop(first);

    let again = job(&jobs, "job-1");

    assert!(again.checkpoint(None).is_ok());
}

#[test]
fn a_cancel_sent_after_the_job_finished_waits_for_the_next_job_with_that_id() {
    let jobs = Jobs::default();
    drop(job(&jobs, "job-1"));

    jobs.cancel("job-1");

    assert!(job(&jobs, "job-1").checkpoint(None).is_err());
}

#[test]
fn check_reports_a_cancel_without_waiting_on_a_pause() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    jobs.pause("job-1");

    assert!(job.check(None).is_ok());
    assert!(!job.cancelling());

    jobs.cancel("job-1");
    assert_eq!(
        job.check(Some(Path::new("/a")))
            .expect_err("cancelled")
            .kind,
        ErrorKind::Cancelled
    );
    assert!(job.cancelling());
}

#[test]
fn should_stop_is_true_only_for_a_cancelled_job() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");

    assert!(!job.should_stop());

    jobs.cancel("job-1");
    assert!(job.should_stop());
}

#[test]
fn a_paused_job_counts_as_parked_only_once_a_worker_stops_and_until_it_goes_on() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    let control = job.control().expect("has an id").clone();
    let mut seen = control.watch();

    jobs.pause("job-1");
    assert!(!control.is_parked(), "nothing has stopped yet");
    assert_eq!(
        *seen.borrow_and_update(),
        Seen {
            signal: Signal::Pause,
            parked: false
        }
    );

    let receiver = checkpoint_in_thread(&job, None);
    seen_parked(&control, true);
    assert!(seen.borrow_and_update().parked, "watchers see the stop");

    jobs.resume("job-1");
    receiver
        .recv_timeout(WAKE_LIMIT)
        .expect("resumed")
        .expect("runs");
    seen_parked(&control, false);
}

#[test]
fn several_workers_keep_the_job_parked_until_the_last_goes_on() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    let control = job.control().expect("has an id").clone();
    jobs.pause("job-1");

    let first = checkpoint_in_thread(&job, None);
    let second = checkpoint_in_thread(&job, None);
    seen_parked(&control, true);

    jobs.cancel("job-1");
    assert!(first.recv_timeout(WAKE_LIMIT).expect("woken").is_err());
    assert!(second.recv_timeout(WAKE_LIMIT).expect("woken").is_err());
    seen_parked(&control, false);
}

/// Polls `future` once, saying whether it finished.
fn poll_once<F: Future>(future: std::pin::Pin<&mut F>) -> Option<F::Output> {
    let waker = futures::task::noop_waker();
    let mut context = std::task::Context::from_waker(&waker);
    match future.poll(&mut context) {
        std::task::Poll::Ready(output) => Some(output),
        std::task::Poll::Pending => None,
    }
}

#[test]
fn an_async_wait_holds_while_paused_and_goes_on_after_resume() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    let control = job.control().expect("has an id").clone();
    jobs.pause("job-1");

    let mut wait = std::pin::pin!(job.wait(None));
    assert!(poll_once(wait.as_mut()).is_none(), "waits while paused");
    assert!(control.is_parked());

    jobs.resume("job-1");
    let result = poll_once(wait.as_mut()).expect("goes on after resume");
    assert!(result.is_ok());
    assert!(!control.is_parked());
}

#[test]
fn an_async_wait_stops_with_the_cancellation_error() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    jobs.pause("job-1");

    let mut wait = std::pin::pin!(job.wait(Some(Path::new("/srv/remote"))));
    assert!(poll_once(wait.as_mut()).is_none());

    jobs.cancel("job-1");
    let error = poll_once(wait.as_mut())
        .expect("woken by the cancel")
        .expect_err("cancelled");
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.path.as_deref(), Some("/srv/remote"));
}

#[test]
fn dropping_an_async_wait_mid_pause_leaves_the_job_unparked() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    let control = job.control().expect("has an id").clone();
    jobs.pause("job-1");

    let mut wait = Box::pin(job.wait(None));
    assert!(poll_once(wait.as_mut()).is_none());
    assert!(control.is_parked());

    drop(wait);

    assert!(!control.is_parked());
}

#[tokio::test]
async fn an_async_wait_wakes_on_a_runtime_when_resumed_from_another_thread() {
    let jobs = Jobs::default();
    let job = job(&jobs, "job-1");
    jobs.pause("job-1");

    let resumer = {
        let jobs = jobs.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            jobs.resume("job-1");
        })
    };

    tokio::time::timeout(WAKE_LIMIT, job.wait(None))
        .await
        .expect("woken by the resume")
        .expect("runs");
    resumer.join().expect("resumer ran");
}

#[test]
fn a_job_without_an_id_never_waits_in_async_code() {
    let job = JobCtx::detached(Jobs::default(), None);
    let mut wait = std::pin::pin!(job.wait(None));

    assert!(matches!(poll_once(wait.as_mut()), Some(Ok(()))));
}
