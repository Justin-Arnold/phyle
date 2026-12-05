use super::*;
use std::path::PathBuf;
use std::sync::mpsc;

const STILL_WAITING: Duration = Duration::from_millis(400);
const WAKE_LIMIT: Duration = Duration::from_secs(5);

fn checkpoint_in_thread(jobs: &Jobs, id: &str, path: Option<&str>) -> mpsc::Receiver<Result<()>> {
    let (sender, receiver) = mpsc::channel();
    let jobs = jobs.clone();
    let id = id.to_string();
    let path = path.map(PathBuf::from);
    thread::spawn(move || {
        let _ = sender.send(jobs.checkpoint(Some(&id), path.as_deref()));
    });
    receiver
}

#[test]
fn a_cancel_sent_before_the_job_starts_still_stops_it() {
    let jobs = Jobs::default();
    jobs.cancel("job-1");

    let _guard = jobs.guard(Some("job-1".to_string()));
    let error = jobs
        .checkpoint(Some("job-1"), Some(Path::new("/srv/item")))
        .expect_err("the early cancel is still in effect");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.message, "The file operation was cancelled.");
    assert_eq!(error.path.as_deref(), Some("/srv/item"));
    assert!(error.batch.is_none());
}

#[test]
fn a_cancelled_checkpoint_without_a_path_has_no_path() {
    let jobs = Jobs::default();
    jobs.cancel("job-1");

    let error = jobs.checkpoint(Some("job-1"), None).expect_err("cancelled");

    assert_eq!(error.path, None);
}

#[test]
fn a_checkpoint_without_a_job_id_never_stops() {
    let jobs = Jobs::default();
    jobs.cancel("");
    jobs.pause("");

    assert!(jobs.checkpoint(None, None).is_ok());
    assert!(!jobs.cancelling(None));
    assert!(!jobs.should_stop(None));
}

#[test]
fn cancelling_one_job_leaves_other_jobs_running() {
    let jobs = Jobs::default();
    jobs.cancel("job-1");

    assert!(jobs.checkpoint(Some("job-2"), None).is_ok());
    assert!(!jobs.cancelling(Some("job-2")));
}

#[test]
fn clones_of_the_registry_share_cancels_and_pauses() {
    let jobs = Jobs::default();
    let clone = jobs.clone();

    jobs.cancel("job-1");
    clone.pause("job-2");

    assert!(clone.cancelling(Some("job-1")));
    assert!(jobs.pause_flagged(Some("job-2")));
}

#[test]
fn a_paused_job_blocks_at_the_checkpoint_until_it_is_resumed() {
    let jobs = Jobs::default();
    jobs.pause("job-1");

    let receiver = checkpoint_in_thread(&jobs, "job-1", None);

    assert_eq!(
        receiver.recv_timeout(STILL_WAITING).err(),
        Some(mpsc::RecvTimeoutError::Timeout),
        "the checkpoint waits while paused"
    );

    jobs.resume("job-1");
    let result = receiver
        .recv_timeout(WAKE_LIMIT)
        .expect("the checkpoint returns after resume");
    assert!(result.is_ok());
}

#[test]
fn cancelling_a_paused_job_wakes_the_checkpoint_with_the_cancellation_error() {
    let jobs = Jobs::default();
    jobs.pause("job-1");

    let receiver = checkpoint_in_thread(&jobs, "job-1", Some("/srv/paused"));

    assert_eq!(
        receiver.recv_timeout(STILL_WAITING).err(),
        Some(mpsc::RecvTimeoutError::Timeout),
        "the checkpoint waits while paused"
    );

    jobs.cancel("job-1");
    let error = receiver
        .recv_timeout(WAKE_LIMIT)
        .expect("the checkpoint returns after cancel")
        .expect_err("the job was cancelled");
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.message, "The file operation was cancelled.");
    assert_eq!(error.path.as_deref(), Some("/srv/paused"));
    assert!(
        jobs.pause_flagged(Some("job-1")),
        "the pause is left in place"
    );
}

#[test]
fn a_job_that_is_both_paused_and_cancelled_stops_at_once() {
    let jobs = Jobs::default();
    jobs.pause("job-1");
    jobs.cancel("job-1");

    let receiver = checkpoint_in_thread(&jobs, "job-1", None);

    let result = receiver
        .recv_timeout(WAKE_LIMIT)
        .expect("the checkpoint does not wait");
    assert_eq!(result.expect_err("cancelled").kind, ErrorKind::Cancelled);
}

#[test]
fn resuming_a_job_does_not_clear_its_cancel() {
    let jobs = Jobs::default();
    jobs.cancel("job-1");
    jobs.resume("job-1");

    assert!(jobs.cancelling(Some("job-1")));
    assert!(jobs.checkpoint(Some("job-1"), None).is_err());
}

#[test]
fn finishing_a_job_lets_its_id_run_again() {
    let jobs = Jobs::default();
    jobs.cancel("job-1");
    jobs.finish("job-1");

    assert!(!jobs.cancelling(Some("job-1")));
    assert!(jobs.checkpoint(Some("job-1"), None).is_ok());
}

#[test]
fn cancelling_reports_a_cancel_without_waiting_on_a_pause() {
    let jobs = Jobs::default();
    jobs.pause("job-1");

    assert!(!jobs.cancelling(Some("job-1")));

    jobs.cancel("job-1");
    assert!(jobs.cancelling(Some("job-1")));
    assert!(!jobs.cancelling(Some("job-2")));
}

#[test]
fn should_stop_is_true_only_for_a_cancelled_job() {
    let jobs = Jobs::default();

    assert!(!jobs.should_stop(Some("job-1")));

    jobs.cancel("job-1");
    assert!(jobs.should_stop(Some("job-1")));
}

#[test]
fn the_guard_clears_both_the_cancel_and_the_pause_for_its_job() {
    let jobs = Jobs::default();
    for id in ["job-1", "job-2"] {
        jobs.cancel(id);
        jobs.pause(id);
    }

    drop(jobs.guard(Some("job-1".to_string())));

    assert!(!jobs.cancel_flagged(Some("job-1")));
    assert!(!jobs.pause_flagged(Some("job-1")));
    assert!(jobs.cancel_flagged(Some("job-2")));
    assert!(jobs.pause_flagged(Some("job-2")));
}

#[test]
fn a_guard_without_a_job_id_clears_nothing() {
    let jobs = Jobs::default();
    jobs.cancel("job-1");
    jobs.pause("job-1");

    drop(jobs.guard(None));

    assert!(jobs.cancel_flagged(Some("job-1")));
    assert!(jobs.pause_flagged(Some("job-1")));
}

#[test]
fn a_cancel_sent_after_the_job_finished_waits_for_the_next_job_with_that_id() {
    let jobs = Jobs::default();
    drop(jobs.guard(Some("job-1".to_string())));

    jobs.cancel("job-1");

    assert!(jobs.checkpoint(Some("job-1"), None).is_err());
}

#[test]
fn job_progress_carries_every_progress_field() {
    let value = serde_json::to_value(JobProgress {
        job_id: "job-1".to_string(),
        operation: "copy".to_string(),
        status: "running".to_string(),
        progress: Progress {
            processed_bytes: 1,
            total_bytes: 2,
            processed_entries: 3,
            total_entries: 4,
            current_path: Some("/a".to_string()),
            current_bytes: 5,
            current_total_bytes: 6,
        },
    })
    .expect("serializes");

    assert_eq!(
        value,
        serde_json::json!({
            "jobId": "job-1",
            "operation": "copy",
            "status": "running",
            "processedBytes": 1,
            "totalBytes": 2,
            "processedEntries": 3,
            "totalEntries": 4,
            "currentPath": "/a",
            "currentBytes": 5,
            "currentTotalBytes": 6,
        })
    );
}
