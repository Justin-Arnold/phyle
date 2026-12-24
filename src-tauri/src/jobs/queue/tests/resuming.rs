//! Resuming, dismissing and clearing up after jobs a quit or crash cut
//! short, and halting the queue as Phyle quits.

use super::*;

const COPY: &str = r#"{"v":1,"kind":"copy","maxConcurrency":null}"#;

fn as_root(mut job: crate::db::StoredJob) -> crate::db::StoredJob {
    job.as_root = true;
    job
}

impl Harness {
    fn resumed(&self) -> Vec<(String, usize, Option<String>)> {
        self.gates.resumed.lock().unwrap().clone()
    }

    /// Waits until the job `id` has been cleared up after.
    fn discards(&self, id: &str) {
        let deadline = Instant::now() + PATIENCE;
        while !self
            .gates
            .discarded
            .lock()
            .unwrap()
            .iter()
            .any(|of| of == id)
        {
            assert!(Instant::now() < deadline, "{id} wasn't cleared up after");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn resume(&self, id: &str, sudo: Option<&str>) -> Result<JobState> {
        block_on(self.queue.resume_interrupted(id, sudo.map(str::to_string)))
    }
}

#[test]
fn resuming_carries_on_in_the_same_job_from_what_was_kept() {
    let h = harness();
    h.queue
        .restore(vec![stored("copy-1", Some(COPY), &["a/1", "a/2"])]);

    let state = h.resume("copy-1", None).expect("resumed");

    assert_eq!(state.id, "copy-1");
    h.have_started(&["a/1"]);
    assert_eq!(h.resumed(), vec![("copy-1".to_string(), 2, None)]);
    h.gates.release("a/1");
    h.reaches("copy-1", JobStatus::Completed);
    assert_eq!(
        h.noted.statuses("copy-1"),
        vec![JobStatus::Running, JobStatus::Completed]
    );
}

#[test]
fn a_resumed_job_waits_its_turn_on_its_disk() {
    let h = harness();
    let id = h.start("a/0");
    h.have_started(&["a/0"]);
    h.queue
        .restore(vec![stored("copy-1", Some(COPY), &["a/1"])]);

    assert_eq!(
        h.resume("copy-1", None).expect("resumed").status,
        JobStatus::Queued
    );
    h.gates.release("a/0");
    h.reaches(&id, JobStatus::Completed);
    h.have_started(&["a/0", "a/1"]);
}

#[test]
fn only_an_interrupted_job_that_kept_its_request_resumes() {
    let h = harness();
    h.queue.restore(vec![stored("copy-1", None, &["a/1"])]);
    let id = h.start("b/1");

    for id in ["copy-1", id.as_str(), "nothing-1"] {
        assert!(h.resume(id, None).is_err(), "{id}");
    }
    assert_eq!(h.status("copy-1"), Some(JobStatus::Interrupted));
    assert!(h.resumed().is_empty());
}

#[test]
fn a_job_run_as_root_asks_for_its_password_to_resume() {
    let h = harness();
    h.queue
        .restore(vec![as_root(stored("copy-1", Some(COPY), &["a/1"]))]);

    let error = h.resume("copy-1", None).expect_err("needs the password");

    assert_eq!(error.kind, ErrorKind::SudoNeedsPassword);
    assert_eq!(h.status("copy-1"), Some(JobStatus::Interrupted));
    assert!(h.gates.started().is_empty());
}

#[test]
fn a_refused_password_leaves_the_job_interrupted_to_try_again() {
    let h = harness();
    h.queue
        .restore(vec![as_root(stored("copy-1", Some(COPY), &["a/1"]))]);
    h.gates.failing.lock().unwrap().insert(
        "a/1".into(),
        Error::new(ErrorKind::SudoRejected, "Wrong password."),
    );
    h.gates.release("a/1");

    h.resume("copy-1", Some("wrong")).expect("resumed");
    h.reaches("copy-1", JobStatus::Interrupted);

    let state = h.queue.state("copy-1").expect("still listed");
    assert!(state.can_resume);
    assert_eq!(
        state.error.map(|error| error.kind),
        Some(ErrorKind::SudoRejected)
    );
    h.resume("copy-1", Some("right")).expect("resumed again");
    h.reaches("copy-1", JobStatus::Completed);
    let resumed = h.resumed();
    assert_eq!(resumed.len(), 2);
    assert_eq!(resumed[0].1, 1, "what was kept is kept for the next try");
    assert_eq!(resumed[1], ("copy-1".into(), 1, Some("right".into())));
}

#[test]
fn dismissing_an_interrupted_job_clears_up_after_it() {
    let h = harness();
    h.queue
        .restore(vec![stored("copy-1", Some(COPY), &["a/1"])]);

    h.queue.dismiss("copy-1");

    h.discards("copy-1");
    assert_eq!(h.status("copy-1"), None);
}

#[test]
fn what_a_job_that_cant_resume_left_is_cleared_up_at_once() {
    let h = harness();
    h.queue.restore(vec![
        stored("copy-1", Some(COPY), &["a/1"]),
        stored("copy-2", None, &["a/2"]),
    ]);

    h.discards("copy-2");
    assert_eq!(*h.gates.discarded.lock().unwrap(), vec!["copy-2"]);
    assert_eq!(h.status("copy-2"), Some(JobStatus::Interrupted));
}

#[test]
fn jobs_a_crash_cut_short_as_they_cancelled_are_cleared_up_and_forgotten() {
    let h = harness();
    let mut job = stored("copy-1", Some(COPY), &["a/1"]);
    job.status = "cancelled".into();

    h.queue.clear_up(vec![job]);

    h.discards("copy-1");
    let deadline = Instant::now() + PATIENCE;
    while !h
        .noted
        .of("copy-1")
        .iter()
        .any(|note| matches!(note, Note::Forget { .. }))
    {
        assert!(Instant::now() < deadline, "its items weren't forgotten");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(h.status("copy-1"), None, "it isn't listed");
}

#[test]
fn halting_pauses_every_job_without_waiting_and_starts_no_more() {
    let h = harness();
    let running = h.start("a/1");
    let waiting = h.start("a/2");
    h.have_started(&["a/1"]);

    h.queue.halt();

    h.reaches(&running, JobStatus::Paused);
    assert!(h.queue.is_closing());
    assert!(block_on(h.queue.start(deleting("b/1"), None)).is_err());
    h.gates.release("a/1");
    std::thread::sleep(Duration::from_millis(20));
    assert_eq!(h.gates.started(), vec!["a/1"], "nothing more starts");
    assert_eq!(h.status(&waiting), Some(JobStatus::Paused));
}

#[test]
fn a_resumed_job_cancelled_clears_up_what_the_crash_left() {
    let h = harness();
    h.queue
        .restore(vec![stored("copy-1", Some(COPY), &["a/1"])]);
    h.resume("copy-1", None).expect("resumed");
    h.have_started(&["a/1"]);

    h.queue.cancel("copy-1");

    h.reaches("copy-1", JobStatus::Cancelled);
    h.discards("copy-1");
    let deadline = Instant::now() + PATIENCE;
    loop {
        let notes = h.noted.of("copy-1");
        if matches!(notes.last(), Some(Note::Forget { .. })) {
            assert!(notes.iter().any(|n| matches!(
                n,
                Note::Status {
                    status: JobStatus::Cancelled,
                    follow_up: JobFollowUp::Cleanup,
                    ..
                }
            )));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "cleanup never released the items"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_resumed_job_that_completes_leaves_nothing_to_clear_up() {
    let h = harness();
    h.queue
        .restore(vec![stored("copy-1", Some(COPY), &["a/1"])]);
    h.resume("copy-1", None).expect("resumed");
    h.gates.release("a/1");

    h.reaches("copy-1", JobStatus::Completed);
    std::thread::sleep(Duration::from_millis(20));
    assert!(h.gates.discarded.lock().unwrap().is_empty());
}
