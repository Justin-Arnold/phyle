//! Tests for the job queue: turns, pause, resume, cancel, and what it sends.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;

use super::places::{resolve, spots_of, Spot};
use super::*;
use crate::backend::scratch::Scratch;
use crate::drives::storage::Disks;
use crate::model::{BatchReport, ItemReport, ItemStatus};
use crate::remote::{RemoteConfig, Remotes};

/// How long a test waits for the queue to get somewhere.
const PATIENCE: Duration = Duration::from_secs(5);

/// A runner whose jobs are deletes of one path each. A job's place is the
/// part of its path before the first slash, and it runs until its path is
/// let go, waiting out pauses and stopping at a cancel.
#[derive(Default)]
struct Gates {
    released: Mutex<HashSet<String>>,
    started: Mutex<Vec<String>>,
    /// Paths whose job fails, with the error.
    failing: Mutex<HashMap<String, Error>>,
    /// Paths whose job ends with one item failed.
    partial: Mutex<HashSet<String>>,
}

impl Gates {
    fn release(&self, path: &str) {
        self.released.lock().unwrap().insert(path.to_string());
    }

    fn started(&self) -> Vec<String> {
        self.started.lock().unwrap().clone()
    }
}

struct Fake(Arc<Gates>);

impl Runner for Fake {
    fn places<'a>(&'a self, request: &'a JobRequest) -> BoxFuture<'a, Vec<Place>> {
        let places = request
            .paths()
            .iter()
            .map(|path| Place::new(path.split('/').next().unwrap_or_default()))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        Box::pin(async move { places })
    }

    fn run(
        &self,
        job: JobCtx,
        request: JobRequest,
        _sudo: Option<String>,
    ) -> BoxFuture<'static, Result<Outcome>> {
        let gates = self.0.clone();
        let path = request.paths().first().cloned().unwrap_or_default();
        Box::pin(async move {
            gates.started.lock().unwrap().push(path.clone());
            loop {
                job.wait(None).await?;
                if gates.released.lock().unwrap().contains(&path) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }

            if let Some(error) = gates.failing.lock().unwrap().remove(&path) {
                return Err(error);
            }
            let item = if gates.partial.lock().unwrap().contains(&path) {
                let error = Error::new(ErrorKind::Denied, "Denied.").at(path.clone());
                ItemReport::error(0, path, None, error, false)
            } else {
                ItemReport::done(0, path, None)
            };
            Ok(Outcome::Batch {
                report: BatchReport::new(vec![item], false),
            })
        })
    }
}

/// Every state sent, in order.
#[derive(Default)]
struct Sent(Mutex<Vec<JobState>>);

impl Emitter for Sent {
    fn changed(&self, state: &JobState) {
        self.0.lock().unwrap().push(state.clone());
    }
}

impl Sent {
    fn of(&self, id: &str) -> Vec<JobState> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|state| state.id == id)
            .cloned()
            .collect()
    }

    fn statuses(&self, id: &str) -> Vec<JobStatus> {
        let mut statuses = self
            .of(id)
            .into_iter()
            .map(|state| state.status)
            .collect::<Vec<_>>();
        statuses.dedup();
        statuses
    }
}

struct Harness {
    queue: Queue,
    gates: Arc<Gates>,
    sent: Arc<Sent>,
    jobs: Jobs,
}

fn harness() -> Harness {
    let gates = Arc::new(Gates::default());
    let sent = Arc::new(Sent::default());
    let jobs = Jobs::default();
    let queue = Queue::new(Arc::new(Fake(gates.clone())), sent.clone(), jobs.clone());
    Harness {
        queue,
        gates,
        sent,
        jobs,
    }
}

fn deleting(path: &str) -> JobStart {
    JobStart {
        request: JobRequest::Delete(Delete {
            paths: vec![path.to_string()],
            disposal: crate::transfer::Disposal::Trash,
        }),
        label: format!("Deleting {path}"),
        detail: String::new(),
        immediate: false,
    }
}

fn block_on<F: Future>(future: F) -> F::Output {
    tauri::async_runtime::block_on(future)
}

impl Harness {
    fn start(&self, path: &str) -> String {
        block_on(self.queue.start(deleting(path), None))
            .expect("started")
            .id
    }

    fn status(&self, id: &str) -> Option<JobStatus> {
        self.queue.state(id).map(|state| state.status)
    }

    /// Waits until the job `id` is in `status`.
    fn reaches(&self, id: &str, status: JobStatus) {
        let deadline = Instant::now() + PATIENCE;
        while self.status(id) != Some(status) {
            assert!(
                Instant::now() < deadline,
                "{id} stayed {:?}, not {status:?}",
                self.status(id)
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Waits until exactly these paths have started. Jobs that start side
    /// by side start in no set order, so the order isn't checked.
    fn have_started(&self, paths: &[&str]) {
        let deadline = Instant::now() + PATIENCE;
        let wanted = paths.iter().copied().collect::<HashSet<_>>();
        loop {
            let started = self.gates.started();
            if started.len() == paths.len()
                && started.iter().all(|path| wanted.contains(path.as_str()))
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "started {started:?}, not {paths:?}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[test]
fn jobs_on_one_disk_take_turns_in_order_and_other_disks_run_alongside() {
    let h = harness();
    let first = h.start("a/1");
    let second = h.start("a/2");
    let third = h.start("a/3");
    let other = h.start("b/1");

    h.have_started(&["a/1", "b/1"]);
    assert_eq!(h.status(&first), Some(JobStatus::Running));
    assert_eq!(h.status(&second), Some(JobStatus::Queued));
    assert_eq!(h.status(&third), Some(JobStatus::Queued));
    assert_eq!(h.status(&other), Some(JobStatus::Running));

    h.gates.release("a/1");
    h.reaches(&first, JobStatus::Completed);
    h.have_started(&["a/1", "b/1", "a/2"]);
    assert_eq!(h.status(&third), Some(JobStatus::Queued));

    for path in ["a/2", "a/3", "b/1"] {
        h.gates.release(path);
    }
    h.reaches(&third, JobStatus::Completed);
    h.have_started(&["a/1", "b/1", "a/2", "a/3"]);
}

#[test]
fn a_job_waits_for_one_queued_before_it_on_a_shared_disk() {
    let h = harness();
    let _a = h.start("a/1");
    // Wants a and b: waits for a.
    let both = block_on(h.queue.start(
        JobStart {
            request: JobRequest::Copy(Transfer {
                items: vec![crate::transfer::BatchItem {
                    from: "a/x".to_string(),
                    to: "b/x".to_string(),
                    overwrite: false,
                    symlink_mode: Default::default(),
                }],
                max_concurrency: None,
            }),
            label: String::new(),
            detail: String::new(),
            immediate: false,
        },
        None,
    ))
    .expect("started")
    .id;
    // Only b, but the job before it wants b too.
    let b = h.start("b/1");

    h.have_started(&["a/1"]);
    assert_eq!(h.status(&both), Some(JobStatus::Queued));
    assert_eq!(h.status(&b), Some(JobStatus::Queued));

    h.gates.release("a/1");
    h.have_started(&["a/1", "a/x"]);
    assert_eq!(h.status(&b), Some(JobStatus::Queued));
}

#[test]
fn start_now_and_immediate_jobs_skip_the_wait() {
    let h = harness();
    let _first = h.start("a/1");
    let waiting = h.start("a/2");
    let mut urgent = deleting("a/3");
    urgent.immediate = true;
    let urgent = block_on(h.queue.start(urgent, None)).expect("started");

    assert_eq!(urgent.status, JobStatus::Running);
    h.have_started(&["a/1", "a/3"]);
    assert_eq!(h.status(&waiting), Some(JobStatus::Queued));

    h.queue.start_now(&waiting);
    h.reaches(&waiting, JobStatus::Running);
    h.have_started(&["a/1", "a/3", "a/2"]);
}

#[test]
fn a_paused_job_gives_up_its_turn_and_waits_again_when_resumed() {
    let h = harness();
    let first = h.start("a/1");
    let second = h.start("a/2");
    h.have_started(&["a/1"]);

    h.queue.pause(&first);
    h.reaches(&first, JobStatus::Paused);
    h.have_started(&["a/1", "a/2"]);
    assert_eq!(h.status(&second), Some(JobStatus::Running));
    assert!(h.sent.statuses(&first).contains(&JobStatus::Pausing));

    // Resumed while a/2 runs: it waits, still stopped.
    h.queue.resume(&first);
    assert_eq!(h.status(&first), Some(JobStatus::Queued));
    h.gates.release("a/1");
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(h.status(&first), Some(JobStatus::Queued));

    h.gates.release("a/2");
    h.reaches(&first, JobStatus::Completed);
    assert_eq!(
        h.sent.statuses(&first),
        vec![
            JobStatus::Running,
            JobStatus::Pausing,
            JobStatus::Paused,
            JobStatus::Queued,
            JobStatus::Running,
            JobStatus::Completed,
        ]
    );
    // It ran once: its work carried on rather than starting again.
    assert_eq!(h.gates.started(), vec!["a/1", "a/2"]);
}

#[test]
fn resuming_before_the_work_stops_carries_on() {
    let h = harness();
    let first = h.start("a/1");
    h.have_started(&["a/1"]);
    let control = {
        let board = h.queue.shared.lock();
        board.entries[0].control.clone()
    };

    // A pause that no checkpoint has reached yet.
    {
        let mut board = h.queue.shared.lock();
        board.entries[0].status = JobStatus::Pausing;
        board.entries[0].control.pause();
    }
    h.queue.resume(&first);

    assert_eq!(h.status(&first), Some(JobStatus::Running));
    assert_eq!(control.signal(), Signal::Run);
}

#[test]
fn a_paused_queued_job_never_starts_until_resumed() {
    let h = harness();
    let _first = h.start("a/1");
    let second = h.start("a/2");
    let third = h.start("a/3");

    h.queue.pause(&second);
    assert_eq!(h.status(&second), Some(JobStatus::Paused));
    h.gates.release("a/1");
    h.reaches(&third, JobStatus::Running);
    assert_eq!(h.status(&second), Some(JobStatus::Paused));

    h.queue.resume(&second);
    h.gates.release("a/3");
    h.reaches(&second, JobStatus::Running);
}

#[test]
fn cancelling_a_queued_job_ends_it_at_once() {
    let h = harness();
    let _first = h.start("a/1");
    let second = h.start("a/2");

    h.queue.cancel(&second);

    assert_eq!(h.status(&second), Some(JobStatus::Cancelled));
    h.gates.release("a/1");
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(h.gates.started(), vec!["a/1"]);
}

#[test]
fn cancelling_a_running_or_paused_job_stops_its_work() {
    let h = harness();
    let running = h.start("a/1");
    let paused = h.start("b/1");
    h.have_started(&["a/1", "b/1"]);
    h.queue.pause(&paused);
    h.reaches(&paused, JobStatus::Paused);

    h.queue.cancel(&running);
    h.queue.cancel(&paused);

    h.reaches(&running, JobStatus::Cancelled);
    h.reaches(&paused, JobStatus::Cancelled);
    assert!(h.sent.statuses(&running).contains(&JobStatus::Cancelling));
}

#[test]
fn a_job_fails_with_its_error_or_its_items_problem() {
    let h = harness();
    h.gates.failing.lock().unwrap().insert(
        "a/1".to_string(),
        Error::new(ErrorKind::Io, "The disk went away."),
    );
    h.gates.partial.lock().unwrap().insert("b/1".to_string());
    let failing = h.start("a/1");
    let partial = h.start("b/1");

    h.gates.release("a/1");
    h.gates.release("b/1");
    h.reaches(&failing, JobStatus::Failed);
    h.reaches(&partial, JobStatus::Failed);

    let failing = h.queue.state(&failing).expect("kept");
    assert_eq!(failing.error.expect("why").message, "The disk went away.");
    let partial = h.queue.state(&partial).expect("kept");
    assert_eq!(partial.failures, 1);
    assert_eq!(partial.error.expect("why").message, "Denied.");
}

#[test]
fn only_the_finishing_state_carries_the_outcome_and_each_change_is_sent_once() {
    let h = harness();
    let id = h.start("a/1");
    h.have_started(&["a/1"]);
    h.gates.release("a/1");
    h.reaches(&id, JobStatus::Completed);

    let sent = h.sent.of(&id);
    let (last, before) = sent.split_last().expect("sent");
    assert!(matches!(last.outcome, Some(Outcome::Batch { .. })));
    assert!(last.finished_at.is_some());
    assert!(before.iter().all(|state| state.outcome.is_none()));
    let changes = sent
        .iter()
        .map(|state| (state.status, state.phase))
        .collect::<Vec<_>>();
    let mut once = changes.clone();
    once.dedup();
    assert_eq!(changes, once);
    assert!(h.queue.list()[0].outcome.is_none());
}

#[test]
fn run_waits_for_the_end() {
    let h = harness();
    h.gates.release("a/1");

    let ended = block_on(h.queue.run(deleting("a/1"), None)).expect("ran");

    assert!(ended.id.starts_with("delete-"));
    assert_eq!(ended.status, JobStatus::Completed);
}

#[test]
fn ids_the_queue_doesnt_hold_go_to_the_other_jobs() {
    let h = harness();
    let search = crate::jobs::JobCtx::detached(h.jobs.clone(), Some("search-1".to_string()));

    h.queue.pause("search-1");
    assert_eq!(search.control().expect("has one").signal(), Signal::Pause);
    h.queue.cancel("search-1");
    assert!(search.cancelling());
}

#[test]
fn dismissing_forgets_only_finished_jobs() {
    let h = harness();
    let running = h.start("a/1");
    let done = h.start("b/1");
    h.gates.release("b/1");
    h.reaches(&done, JobStatus::Completed);

    h.queue.dismiss(&running);
    h.queue.dismiss(&done);

    assert!(h.queue.state(&running).is_some());
    assert!(h.queue.state(&done).is_none());
}

#[test]
fn shutdown_cancels_everything_and_waits_for_the_work_to_stop() {
    let h = harness();
    let running = h.start("a/1");
    let queued = h.start("a/2");
    h.have_started(&["a/1"]);
    assert!(h.queue.is_busy());

    block_on(h.queue.shutdown(PATIENCE));

    assert!(!h.queue.is_busy());
    assert!(h.queue.is_closing());
    assert_eq!(h.status(&running), Some(JobStatus::Cancelled));
    assert_eq!(h.status(&queued), Some(JobStatus::Queued));
    assert_eq!(h.gates.started(), vec!["a/1"]);
    let refused = block_on(h.queue.start(deleting("c/1"), None));
    assert_eq!(refused.unwrap_err().kind, ErrorKind::Cancelled);
}

#[test]
fn the_counting_phase_is_sent() {
    let h = harness();
    let id = h.start("a/1");
    h.have_started(&["a/1"]);
    let sink: Arc<dyn Sink> = h.queue.shared.clone();

    sink.phase(&id, Phase::Counting);
    assert_eq!(h.queue.state(&id).expect("kept").phase, Phase::Counting);
    sink.phase(&id, Phase::Working);

    let phases = h
        .sent
        .of(&id)
        .iter()
        .map(|state| state.phase)
        .collect::<Vec<_>>();
    assert_eq!(
        phases,
        vec![Phase::Working, Phase::Counting, Phase::Working]
    );
}

#[test]
fn finished_jobs_beyond_the_keep_are_forgotten_oldest_first() {
    let h = harness();
    let mut ids = Vec::new();
    for number in 0..KEEP_FINISHED + 2 {
        let path = format!("p{number}/1");
        h.gates.release(&path);
        ids.push(
            block_on(h.queue.run(deleting(&path), None))
                .expect("ran")
                .id,
        );
    }

    assert!(h.queue.state(&ids[0]).is_none());
    assert!(h.queue.state(&ids[1]).is_none());
    assert!(h.queue.state(&ids[2]).is_some());
    assert_eq!(h.queue.list().len(), KEEP_FINISHED);
}

// Places.

/// A remote's id, scheme and options.
type Config<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)]);

fn remotes_with(configs: &[Config<'_>]) -> Remotes {
    let remotes = Remotes::default();
    for (id, scheme, options) in configs {
        remotes
            .register(RemoteConfig {
                id: (*id).to_string(),
                name: (*id).to_string(),
                scheme: (*scheme).to_string(),
                root: None,
                options: options
                    .iter()
                    .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
                    .collect(),
            })
            .expect("registered");
    }
    remotes
}

fn delete_of(paths: &[&str]) -> JobRequest {
    JobRequest::Delete(Delete {
        paths: paths.iter().map(|path| (*path).to_string()).collect(),
        disposal: crate::transfer::Disposal::Trash,
    })
}

#[test]
fn a_share_and_its_server_share_a_place_but_sftp_on_the_host_doesnt() {
    let remotes = remotes_with(&[
        ("media", "smb", &[("endpoint", "smb://NAS.local/Media")]),
        ("server", "smb", &[("endpoint", "smb://nas.local")]),
        ("shell", "sftp", &[("endpoint", "nas.local")]),
    ]);

    let places = |path: &str| resolve(spots_of(&delete_of(&[path]), &remotes), |_| None);

    assert_eq!(
        places("remote://media/x"),
        places("remote://server/Media/x")
    );
    assert_eq!(
        places("remote://media/x").into_iter().collect::<Vec<_>>(),
        vec![Place::new("server:nas.local:445")]
    );
    assert_eq!(
        places("remote://shell/x").into_iter().collect::<Vec<_>>(),
        vec![Place::new("server:nas.local:22")]
    );
}

#[test]
fn local_paths_are_placed_on_their_disks() {
    let remotes = Remotes::default();
    let request = delete_of(&["/home/me/a", "/mnt/usb/b", "/run/tmpfs/c", "/nowhere/d"]);
    let disks = |path: &str| match path {
        "/home/me/a" => Some(Disks::Block(vec!["nvme0n1".to_string(), "sdb".to_string()])),
        "/mnt/usb/b" => Some(Disks::Block(vec!["sdc".to_string()])),
        "/run/tmpfs/c" => Some(Disks::Mount("tmpfs".to_string())),
        _ => None,
    };

    let places = resolve(spots_of(&request, &remotes), disks)
        .into_iter()
        .map(|place| place.name().to_string())
        .collect::<Vec<_>>();

    assert_eq!(
        places,
        vec![
            "disk:nvme0n1",
            "disk:sdb",
            "disk:sdc",
            "local",
            "mount:tmpfs"
        ]
    );
}

#[test]
fn an_archive_job_also_works_in_the_temporary_folder() {
    let remotes = Remotes::default();
    let request = JobRequest::Extract(Extract {
        paths: vec!["/a/b.zip".to_string()],
        destination_directory: "/a".to_string(),
    });

    let spots = spots_of(&request, &remotes);

    assert!(spots.contains(&Spot::Local(std::env::temp_dir())));
}

#[test]
fn a_measure_has_no_places() {
    let request = JobRequest::Measure(Measure {
        paths: vec!["/a".to_string()],
    });

    assert!(spots_of(&request, &Remotes::default()).is_empty());
}

// The work of each kind.

fn detached() -> JobCtx {
    JobCtx::detached(Jobs::default(), Some("work-1".to_string()))
}

fn steps(folder: &Path, renames: &[(&str, &str)]) -> Rename {
    Rename {
        steps: renames
            .iter()
            .map(|(from, to)| RenameStep {
                from: Scratch::text(&folder.join(from)),
                to: Scratch::text(&folder.join(to)),
                item: Scratch::text(&folder.join(from)),
            })
            .collect(),
    }
}

#[test]
fn a_batch_rename_runs_every_step() {
    let root = Scratch::new("queue-rename");
    std::fs::write(root.join("a"), "a").unwrap();
    std::fs::write(root.join("b"), "b").unwrap();
    let folder = root.join("");

    let outcome = block_on(execute(
        &detached(),
        &Remotes::default(),
        JobRequest::Rename(steps(
            &folder,
            &[("a", "t0"), ("b", "t1"), ("t0", "b"), ("t1", "a")],
        )),
        None,
    ))
    .expect("ran");

    let Outcome::Renamed { renamed } = outcome else {
        panic!("not a rename");
    };
    assert!(renamed.failure.is_none() && renamed.stuck.is_none() && !renamed.cancelled);
    assert_eq!(std::fs::read_to_string(root.join("a")).unwrap(), "b");
    assert_eq!(std::fs::read_to_string(root.join("b")).unwrap(), "a");
}

#[test]
fn a_failed_rename_puts_back_what_was_renamed() {
    let root = Scratch::new("queue-rename-back");
    std::fs::write(root.join("a"), "a").unwrap();
    std::fs::write(root.join("b"), "b").unwrap();
    std::fs::write(root.join("taken"), "taken").unwrap();
    let folder = root.join("");

    let outcome = block_on(execute(
        &detached(),
        &Remotes::default(),
        JobRequest::Rename(steps(&folder, &[("a", "t0"), ("b", "taken")])),
        None,
    ))
    .expect("ran");

    let Outcome::Renamed { renamed } = &outcome else {
        panic!("not a rename");
    };
    let failure = renamed.failure.as_ref().expect("failed");
    assert_eq!(failure.item, Scratch::text(&root.join("b")));
    assert_eq!(failure.reason.kind, ErrorKind::Exists);
    assert!(renamed.stuck.is_none());
    assert_eq!(std::fs::read_to_string(root.join("a")).unwrap(), "a");
    assert_eq!(
        std::fs::read_to_string(root.join("taken")).unwrap(),
        "taken"
    );
    let problem = outcome.problem().expect("a problem");
    assert!(problem
        .message
        .starts_with("Couldn’t rename “b”, so nothing was renamed: "));
}

#[test]
fn a_cancelled_rename_puts_back_what_was_renamed() {
    let root = Scratch::new("queue-rename-cancel");
    std::fs::write(root.join("a"), "a").unwrap();
    let folder = root.join("");
    let job = detached();
    job.control().expect("has one").cancel();

    let outcome = block_on(execute(
        &job,
        &Remotes::default(),
        JobRequest::Rename(steps(&folder, &[("a", "t0"), ("t0", "z")])),
        None,
    ))
    .expect("ran");

    let Outcome::Renamed { renamed } = outcome else {
        panic!("not a rename");
    };
    assert!(renamed.cancelled);
    assert!(root.join("a").exists());
}

#[test]
fn a_permanent_delete_counts_each_entry_first() {
    let root = Scratch::new("queue-delete");
    std::fs::create_dir_all(root.join("folder/inner")).unwrap();
    std::fs::write(root.join("folder/inner/a"), "a").unwrap();
    std::fs::write(root.join("folder/b"), "b").unwrap();
    std::fs::write(root.join("lone"), "c").unwrap();
    let job = detached();

    let outcome = block_on(execute(
        &job,
        &Remotes::default(),
        JobRequest::Delete(Delete {
            paths: vec![
                Scratch::text(&root.join("folder")),
                Scratch::text(&root.join("lone")),
            ],
            disposal: crate::transfer::Disposal::Permanent,
        }),
        None,
    ))
    .expect("ran");

    let Outcome::Batch { report } = outcome else {
        panic!("not a batch");
    };
    assert!(report.all_done());
    let progress = job.meter().snapshot();
    assert_eq!((progress.processed_entries, progress.total_entries), (5, 5));
    assert!(!root.join("folder").exists() && !root.join("lone").exists());
}

#[test]
fn a_cancelled_delete_leaves_every_item() {
    let root = Scratch::new("queue-delete-cancel");
    std::fs::create_dir_all(root.join("folder")).unwrap();
    std::fs::write(root.join("folder/a"), "a").unwrap();
    let job = detached();
    job.control().expect("has one").cancel();

    let error = block_on(execute(
        &job,
        &Remotes::default(),
        JobRequest::Delete(Delete {
            paths: vec![Scratch::text(&root.join("folder"))],
            disposal: crate::transfer::Disposal::Permanent,
        }),
        None,
    ))
    .expect_err("cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    let report = error.batch.expect("with its report");
    assert_eq!(report.items[0].status, ItemStatus::Cancelled);
    assert!(root.join("folder/a").exists());
}

#[test]
fn a_delete_request_must_say_where_items_go() {
    let parsed = serde_json::from_str::<JobRequest>(r#"{"kind":"delete","paths":["/a"]}"#);

    assert!(parsed.is_err());
}

// Retry.

/// How an item ends: its status, whether it was touched, and the error.
type End = (ItemStatus, bool, ErrorKind);

/// A runner that copies by the rules in `outcomes`: each item's `from`
/// names how it ends, run by run.
struct Scripted {
    /// How each item ends, by its `from`: taken in turn, one per run.
    outcomes: Mutex<HashMap<String, Vec<End>>>,
    /// The items each run was given, with whether it ran as root.
    runs: Mutex<Vec<(Vec<String>, bool)>>,
}

impl Runner for Scripted {
    fn places<'a>(&'a self, _request: &'a JobRequest) -> BoxFuture<'a, Vec<Place>> {
        Box::pin(async { Vec::new() })
    }

    fn run(
        &self,
        _job: JobCtx,
        request: JobRequest,
        sudo: Option<String>,
    ) -> BoxFuture<'static, Result<Outcome>> {
        let JobRequest::Copy(copy) = request else {
            panic!("a copy");
        };
        let froms = copy
            .items
            .iter()
            .map(|item| item.from.clone())
            .collect::<Vec<_>>();
        self.runs
            .lock()
            .unwrap()
            .push((froms.clone(), sudo.is_some()));
        let mut outcomes = self.outcomes.lock().unwrap();
        let items = copy
            .items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let (status, affected, kind) = outcomes
                    .get_mut(&item.from)
                    .filter(|left| !left.is_empty())
                    .map_or((ItemStatus::Completed, false, ErrorKind::Io), |left| {
                        left.remove(0)
                    });
                if status == ItemStatus::Completed {
                    ItemReport::done(index, item.from.clone(), Some(item.to.clone()))
                } else {
                    let error = Error::new(kind, format!("{} went wrong.", item.from));
                    ItemReport::error(
                        index,
                        item.from.clone(),
                        Some(item.to.clone()),
                        error,
                        affected,
                    )
                }
            })
            .collect();
        let report = BatchReport::new(items, false);
        Box::pin(async move { Ok(Outcome::Batch { report }) })
    }
}

fn scripted(rules: &[(&str, &[End])]) -> (Queue, Arc<Scripted>, Arc<Sent>) {
    let runner = Arc::new(Scripted {
        outcomes: Mutex::new(
            rules
                .iter()
                .map(|(from, ends)| ((*from).to_string(), ends.to_vec()))
                .collect(),
        ),
        runs: Mutex::default(),
    });
    let sent = Arc::new(Sent::default());
    let queue = Queue::new(runner.clone(), sent.clone(), Jobs::default());
    (queue, runner, sent)
}

fn copying(froms: &[&str]) -> JobStart {
    JobStart {
        request: JobRequest::Copy(Transfer {
            items: froms
                .iter()
                .map(|from| crate::transfer::BatchItem {
                    from: (*from).to_string(),
                    to: format!("{from}-copy"),
                    overwrite: false,
                    symlink_mode: Default::default(),
                })
                .collect(),
            max_concurrency: None,
        }),
        label: String::new(),
        detail: String::new(),
        immediate: false,
    }
}

/// Retries `id` and waits for it to finish again.
fn retried(queue: &Queue, sent: &Sent, id: &str, sudo: Option<&str>) -> JobState {
    let before = sent.of(id).len();
    queue.retry(id, sudo.map(str::to_string)).expect("retried");
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(state) = sent.of(id)[before..]
            .iter()
            .find(|state| state.status.is_finished())
        {
            return state.clone();
        }
        assert!(Instant::now() < deadline, "the retry never finished");
        std::thread::sleep(Duration::from_millis(2));
    }
}

const FAILED: End = (ItemStatus::Failed, false, ErrorKind::Io);
const DENIED: End = (ItemStatus::Failed, false, ErrorKind::Denied);
const HALF_DONE: End = (ItemStatus::Partial, true, ErrorKind::Io);
const REFUSED: End = (ItemStatus::Failed, false, ErrorKind::SudoRejected);

#[test]
fn a_retry_runs_the_untouched_failures_and_merges_them_in_place() {
    let (queue, runner, sent) = scripted(&[
        ("/b", &[FAILED]),
        ("/c", &[HALF_DONE]),
        ("/d", &[FAILED, FAILED]),
    ]);
    let first = block_on(queue.run(copying(&["/a", "/b", "/c", "/d"]), None)).expect("ran");
    assert_eq!(first.status, JobStatus::Failed);
    assert!(first.can_retry);
    assert_eq!(first.failures, 3);

    let again = retried(&queue, &sent, &first.id, None);

    assert_eq!(
        runner.runs.lock().unwrap()[1],
        (vec!["/b".to_string(), "/d".to_string()], false)
    );
    // The event carries the retry's own report: just the two items.
    let Some(Outcome::Batch { report }) = &again.outcome else {
        panic!("a batch");
    };
    assert_eq!(report.items.len(), 2);
    // The job's own count is the merged one: c stays half done, d failed again.
    assert_eq!(again.status, JobStatus::Failed);
    assert_eq!(again.failures, 2);
    assert_eq!(
        again
            .failed
            .iter()
            .map(|item| item.path.as_str())
            .collect::<Vec<_>>(),
        vec!["/c", "/d"]
    );
    assert!(again.can_retry);
    assert_eq!(again.id, first.id);
}

#[test]
fn a_retry_that_completes_the_rest_completes_the_job() {
    let (queue, _, sent) = scripted(&[("/b", &[FAILED])]);
    let first = block_on(queue.run(copying(&["/a", "/b"]), None)).expect("ran");

    let again = retried(&queue, &sent, &first.id, None);

    assert_eq!(again.status, JobStatus::Completed);
    assert_eq!(again.failures, 0);
    assert!(!again.can_retry);
}

#[test]
fn a_sudo_retry_runs_only_the_denied_items_as_root() {
    let (queue, runner, sent) = scripted(&[("/a", &[DENIED]), ("/b", &[FAILED])]);
    let first = block_on(queue.run(copying(&["/a", "/b"]), None)).expect("ran");
    assert!(first.can_retry_as_root);

    let again = retried(&queue, &sent, &first.id, Some("secret"));

    assert_eq!(
        runner.runs.lock().unwrap()[1],
        (vec!["/a".to_string()], true)
    );
    assert_eq!(again.failures, 1);
    assert!(!again.can_retry_as_root);
}

#[test]
fn a_refused_password_leaves_the_job_as_it_was() {
    let (queue, _, sent) = scripted(&[("/a", &[DENIED, REFUSED])]);
    let first = block_on(queue.run(copying(&["/a"]), None)).expect("ran");

    let again = retried(&queue, &sent, &first.id, Some("wrong"));

    assert_eq!(again.status, JobStatus::Failed);
    assert_eq!(again.error.expect("why").kind, ErrorKind::SudoRejected);
    assert!(again.outcome.is_none());
    // Still denied, so the password can be asked for again.
    assert!(again.can_retry_as_root);
}

#[test]
fn only_a_failed_job_with_untouched_items_can_be_retried() {
    let (queue, _, _) = scripted(&[("/a", &[HALF_DONE])]);
    let done = block_on(queue.run(copying(&["/b"]), None)).expect("ran");
    let half = block_on(queue.run(copying(&["/a"]), None)).expect("ran");

    assert_eq!(
        queue.retry(&done.id, None).unwrap_err().kind,
        ErrorKind::InvalidInput
    );
    assert!(!half.can_retry);
    assert_eq!(
        queue.retry(&half.id, None).unwrap_err().kind,
        ErrorKind::InvalidInput
    );
    assert_eq!(
        queue.retry("gone", None).unwrap_err().kind,
        ErrorKind::Missing
    );
}

#[test]
fn a_sudo_retry_is_for_items_on_this_computer() {
    let request = JobRequest::Copy(Transfer {
        items: vec![crate::transfer::BatchItem {
            from: "/a".to_string(),
            to: "remote://nas/a".to_string(),
            overwrite: false,
            symlink_mode: Default::default(),
        }],
        max_concurrency: None,
    });
    let error = Error::new(ErrorKind::Denied, "Denied.");
    let outcome = Outcome::Batch {
        report: BatchReport::new(
            vec![ItemReport::error(
                0,
                "/a".to_string(),
                Some("remote://nas/a".to_string()),
                error,
                false,
            )],
            false,
        ),
    };

    assert!(retry::again(&request, Some(&outcome), true).is_err());
    assert!(retry::again(&request, Some(&outcome), false).is_ok());
}
