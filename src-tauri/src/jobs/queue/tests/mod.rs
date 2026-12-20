//! Tests for the job queue: turns, pause, resume, cancel, and what it sends.

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::future::BoxFuture;

use super::places::{resolve, spots_of, Spot};
use super::*;
use crate::backend::scratch::Scratch;
use crate::drives::storage::Disks;
use crate::model::{BatchReport, ItemReport, ItemStatus};
use crate::remote::{RemoteConfig, Remotes};

mod records;
mod resuming;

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
    /// Each job resumed: its id, how many items were kept, and its password.
    resumed: Mutex<Vec<(String, usize, Option<String>)>>,
    /// Each job cleared up after.
    discarded: Mutex<Vec<String>>,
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

    fn resume(
        &self,
        job: JobCtx,
        request: JobRequest,
        kept: Arc<Kept>,
        sudo: Option<String>,
    ) -> BoxFuture<'static, Result<Outcome>> {
        self.0.resumed.lock().unwrap().push((
            job.id().unwrap_or_default().to_string(),
            kept.items.len(),
            sudo.clone(),
        ));
        self.run(job, request, sudo)
    }

    fn discard(
        &self,
        id: String,
        _request: JobRequest,
        _kept: Arc<Kept>,
    ) -> BoxFuture<'static, ()> {
        self.0.discarded.lock().unwrap().push(id);
        Box::pin(async {})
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

/// Every note the journal was given, in order.
#[derive(Default)]
struct Noted {
    notes: Mutex<Vec<Note>>,
    /// Refuses every write, as a journal on a full disk would.
    refusing: AtomicBool,
    /// What the UI was sent, to check a job's row was written first.
    sent: Mutex<Option<Arc<Sent>>>,
    /// Jobs the UI heard of before their row was written.
    early: Mutex<Vec<String>>,
}

impl Journal for Noted {
    fn note(&self, note: Note) {
        self.notes.lock().unwrap().push(note);
    }

    fn write(&self, note: Note) -> bool {
        if self.refusing.load(Ordering::SeqCst) {
            return false;
        }
        if let Note::Begin(row) = &note {
            let sent = self.sent.lock().unwrap().clone();
            if sent.is_some_and(|sent| !sent.of(&row.id).is_empty()) {
                self.early.lock().unwrap().push(row.id.clone());
            }
        }
        self.notes.lock().unwrap().push(note);
        true
    }

    fn finish(&self, _within: Duration) -> bool {
        true
    }
}

impl Noted {
    fn watching(sent: &Arc<Sent>) -> Arc<Self> {
        let noted = Arc::new(Self::default());
        *noted.sent.lock().unwrap() = Some(sent.clone());
        noted
    }

    /// The notes about job `id`.
    fn of(&self, id: &str) -> Vec<Note> {
        self.notes
            .lock()
            .unwrap()
            .iter()
            .filter(|note| match note {
                Note::Begin(row) => row.id == id,
                Note::Status { id: of, .. }
                | Note::Progress { id: of, .. }
                | Note::Requeued { id: of, .. }
                | Note::Dismissed { id: of }
                | Note::Items { id: of, .. }
                | Note::Placing { id: of, .. }
                | Note::Cursor { id: of, .. }
                | Note::Forget { id: of }
                | Note::Unresumable { id: of } => of == id,
                Note::MoveTags { .. } => false,
            })
            .cloned()
            .collect()
    }

    /// The statuses noted for job `id`, in order.
    fn statuses(&self, id: &str) -> Vec<JobStatus> {
        self.of(id)
            .into_iter()
            .filter_map(|note| match note {
                Note::Status { status, .. } => Some(status),
                _ => None,
            })
            .collect()
    }
}

struct Harness {
    queue: Queue,
    gates: Arc<Gates>,
    sent: Arc<Sent>,
    jobs: Jobs,
    noted: Arc<Noted>,
}

fn harness() -> Harness {
    let gates = Arc::new(Gates::default());
    let sent = Arc::new(Sent::default());
    let jobs = Jobs::default();
    let noted = Noted::watching(&sent);
    let queue = Queue::new(
        Arc::new(Fake(gates.clone())),
        sent.clone(),
        noted.clone(),
        jobs.clone(),
    );
    Harness {
        queue,
        gates,
        sent,
        jobs,
        noted,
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
    h.gates.partial.lock().unwrap().insert("p0/1".into());
    h.queue.restore(vec![stored(
        "copy-old",
        Some(r#"{"v":1,"kind":"copy"}"#),
        &["x/1"],
    )]);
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
    assert!(h
        .noted
        .of(&ids[0])
        .iter()
        .any(|note| matches!(note, Note::Dismissed { .. })));
    assert!(h.queue.state(&ids[1]).is_none());
    assert!(h.queue.state(&ids[2]).is_some());
    // The interrupted job is older, but stays.
    assert!(h.queue.state("copy-old").is_some());
    assert_eq!(h.queue.list().len(), KEEP_FINISHED + 1);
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
        let (trash, copies) = match request {
            JobRequest::Copy(copy) => (None, copy.items),
            JobRequest::Sync(sync) => (Some(sync.trash), sync.items),
            _ => panic!("a copy or a sync"),
        };
        let froms = trash
            .iter()
            .flatten()
            .cloned()
            .chain(copies.iter().map(|item| item.from.clone()))
            .collect::<Vec<_>>();
        self.runs.lock().unwrap().push((froms, sudo.is_some()));
        let mut outcomes = self.outcomes.lock().unwrap();
        let mut end = |index: usize, from: &str, to: Option<&str>| {
            let (status, affected, kind) = outcomes
                .get_mut(from)
                .filter(|left| !left.is_empty())
                .map_or((ItemStatus::Completed, false, ErrorKind::Io), |left| {
                    left.remove(0)
                });
            let to = to.map(str::to_string);
            if status == ItemStatus::Completed {
                ItemReport::done(index, from.to_string(), to)
            } else {
                let error = Error::new(kind, format!("{from} went wrong."));
                ItemReport::error(index, from.to_string(), to, error, affected)
            }
        };

        // A sync trashes first, then copies what that didn't block, as
        // the real one does.
        let trashed = trash.map(|trash| {
            let items = trash
                .iter()
                .enumerate()
                .map(|(index, path)| end(index, path, None))
                .collect::<Vec<_>>();
            BatchReport::new(items, false)
        });
        let blocked = trashed
            .iter()
            .flat_map(|report| &report.items)
            .filter(|item| item.status != ItemStatus::Completed)
            .map(|item| item.from.clone())
            .collect::<HashSet<_>>();
        let items = copies
            .iter()
            .filter(|item| !blocked.contains(&item.to))
            .enumerate()
            .map(|(index, item)| end(index, &item.from, Some(&item.to)))
            .collect();
        let copied = BatchReport::new(items, false);
        let outcome = match trashed {
            Some(trashed) => Outcome::Synced { trashed, copied },
            None => Outcome::Batch { report: copied },
        };
        Box::pin(async move { Ok(outcome) })
    }
}

fn scripted(rules: &[(&str, &[End])]) -> (Queue, Arc<Scripted>, Arc<Sent>) {
    let (queue, runner, sent, _) = scripted_noted(rules);
    (queue, runner, sent)
}

fn scripted_noted(rules: &[(&str, &[End])]) -> (Queue, Arc<Scripted>, Arc<Sent>, Arc<Noted>) {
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
    let noted = Noted::watching(&sent);
    let queue = Queue::new(runner.clone(), sent.clone(), noted.clone(), Jobs::default());
    (queue, runner, sent, noted)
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
fn a_sync_retry_trashes_again_and_copies_what_the_trash_held_back() {
    let (queue, runner, sent) = scripted(&[("/old-b", &[FAILED]), ("/new-c", &[FAILED])]);
    let item = |from: &str, to: &str| crate::transfer::BatchItem {
        from: from.to_string(),
        to: to.to_string(),
        overwrite: false,
        symlink_mode: Default::default(),
    };
    let start = JobStart {
        request: JobRequest::Sync(FolderSync {
            trash: vec!["/old-a".to_string(), "/old-b".to_string()],
            items: vec![
                item("/new-a", "/old-a"),
                item("/new-b", "/old-b"),
                item("/new-c", "/dest-c"),
            ],
            max_concurrency: None,
        }),
        label: String::new(),
        detail: String::new(),
        immediate: false,
    };
    let first = block_on(queue.run(start, None)).expect("ran");
    assert_eq!(first.status, JobStatus::Failed);
    assert!(first.can_retry);

    let again = retried(&queue, &sent, &first.id, None);

    // The failed Trash move, the failed copy, then the copy it held back.
    assert_eq!(
        runner.runs.lock().unwrap()[1],
        (
            vec![
                "/old-b".to_string(),
                "/new-c".to_string(),
                "/new-b".to_string()
            ],
            false
        )
    );
    assert_eq!(again.status, JobStatus::Completed, "{again:?}");
    assert_eq!(again.failures, 0);
    assert!(!again.can_retry);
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

#[test]
fn a_password_sent_with_a_remote_item_is_refused_not_dropped() {
    let (queue, runner, _sent) = scripted(&[]);
    let mut start = copying(&["/a"]);
    if let JobRequest::Copy(transfer) = &mut start.request {
        transfer.items[0].to = "remote://nas/a".to_string();
    }

    let error = block_on(queue.start(start, Some("pw".to_string()))).expect_err("refused");

    assert_eq!(error.kind, ErrorKind::InvalidInput);
    assert!(runner.runs.lock().unwrap().is_empty());
    assert!(queue.list().is_empty());
}

#[test]
fn a_job_is_in_the_journal_before_anything_is_sent_about_it() {
    let h = harness();
    let id = h.start("a/1");
    h.gates.release("a/1");
    h.reaches(&id, JobStatus::Completed);

    let notes = h.noted.of(&id);
    let Some(Note::Begin(row)) = notes.first() else {
        panic!("the row comes first: {notes:?}");
    };
    assert_eq!(row.operation, "delete");
    assert_eq!(row.items.len(), 1);
    assert_eq!(row.items[0].source, "a/1");
    assert!(h.noted.early.lock().unwrap().is_empty());
    assert_eq!(
        h.noted.statuses(&id),
        [JobStatus::Running, JobStatus::Completed]
    );
}

#[test]
fn the_journal_hears_why_a_job_failed() {
    let h = harness();
    h.gates
        .failing
        .lock()
        .unwrap()
        .insert("a/1".into(), Error::new(ErrorKind::Io, "Disk on fire."));
    let id = h.start("a/1");
    h.gates.release("a/1");
    h.reaches(&id, JobStatus::Failed);

    let failed = h.noted.of(&id).into_iter().find_map(|note| match note {
        Note::Status {
            status: JobStatus::Failed,
            error,
            ..
        } => Some(error),
        _ => None,
    });
    assert_eq!(failed, Some(Some("Disk on fire.".to_string())));
}

#[test]
fn a_paused_and_dismissed_job_is_noted_each_time() {
    let h = harness();
    let id = h.start("a/1");
    h.queue.pause(&id);
    h.reaches(&id, JobStatus::Paused);
    h.queue.resume(&id);
    h.gates.release("a/1");
    h.reaches(&id, JobStatus::Completed);
    h.queue.dismiss(&id);

    let statuses = h.noted.statuses(&id);
    assert!(statuses.contains(&JobStatus::Paused), "{statuses:?}");
    assert_eq!(statuses.last(), Some(&JobStatus::Completed));
    assert!(matches!(
        h.noted.of(&id).last(),
        Some(Note::Dismissed { .. })
    ));
}

#[test]
fn a_job_the_journal_couldnt_take_still_runs_unwritten() {
    let h = harness();
    h.noted.refusing.store(true, Ordering::SeqCst);
    let id = h.start("a/1");
    h.gates.release("a/1");
    h.reaches(&id, JobStatus::Completed);

    assert!(h.noted.of(&id).is_empty());
}

#[test]
fn measuring_is_never_journalled() {
    let h = harness();
    let state = block_on(h.queue.start(
        JobStart {
            request: JobRequest::Measure(Measure {
                paths: vec!["a/1".into()],
            }),
            label: "Measuring".into(),
            detail: String::new(),
            immediate: false,
        },
        None,
    ))
    .expect("started");

    assert!(h.noted.of(&state.id).is_empty());
}

#[test]
fn clearing_and_pruning_preserve_a_real_retry_until_it_finishes() {
    use crate::db::{Db, LogLine};
    let scratch = Scratch::new("journal-live-retry");
    let store = Db::open_scratch(scratch.join("phyle.db")).unwrap();
    let (_, runner, sent) = scripted(&[("/a", &[DENIED]), ("/b", &[HALF_DONE])]);
    let journal = DbJournal::start(store.journal_writer().unwrap(), || {}, || {});
    let queue = Queue::new(runner, sent.clone(), Arc::new(journal), Jobs::default());
    let retry = block_on(queue.run(copying(&["/a"]), None)).unwrap();
    assert!(retry.can_retry && retry.can_retry_as_root);
    let failed = block_on(queue.run(copying(&["/b"]), None)).unwrap();
    assert!(!failed.can_retry && !failed.can_retry_as_root);
    queue.flush_journal().unwrap();
    let page = store.journal_clear(120).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].id, retry.id);
    assert!(!page.can_clear);
    assert!(queue.state(&failed.id).is_some());

    store
        .journal_writer()
        .unwrap()
        .write(|batch| {
            for _ in 0..=200 {
                batch.log_line(
                    LogLine {
                        operation: "rename".into(),
                        label: "Renamed".into(),
                        detail: String::new(),
                        path: None,
                        failed: false,
                    },
                    i64::MAX,
                )?;
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(store.journal_clear(120).unwrap().entries[0].id, retry.id);
    assert_eq!(
        retried(&queue, &sent, &retry.id, Some("test")).status,
        JobStatus::Completed
    );
    queue.flush_journal().unwrap();
    assert_eq!(
        store.journal_list(120).unwrap().entries[0].status,
        "completed"
    );
    assert!(store.journal_clear(120).unwrap().entries.is_empty());
    assert!(queue.finish_journal(PATIENCE));
}

#[test]
fn a_retry_writes_the_items_it_runs_again_at_their_places() {
    let (queue, _, sent, noted) = scripted_noted(&[("/b", &[FAILED]), ("/d", &[FAILED])]);
    let first = block_on(queue.run(copying(&["/a", "/b", "/c", "/d"]), None)).expect("ran");

    retried(&queue, &sent, &first.id, None);

    let requeued = noted.of(&first.id).into_iter().find_map(|note| match note {
        Note::Requeued { items, .. } => Some(items),
        _ => None,
    });
    let items = requeued.expect("the retry is noted");
    let places: Vec<(u32, &str)> = items
        .iter()
        .map(|item| (item.position, item.source.as_str()))
        .collect();
    assert_eq!(places, [(1, "/b"), (3, "/d")]);
}

fn stored(id: &str, request: Option<&str>, items: &[&str]) -> crate::db::StoredJob {
    crate::db::StoredJob {
        id: id.into(),
        operation: "copy".into(),
        label: format!("Copying {id}"),
        detail: String::new(),
        status: "interrupted".into(),
        request: request.map(str::to_string),
        as_root: false,
        cursor: None,
        progress: serde_json::json!({
            "processedBytes": 30, "totalBytes": 100, "processedEntries": 1, "totalEntries": 2
        }),
        created_at: 10,
        updated_at: 20,
        items: items
            .iter()
            .enumerate()
            .map(|(position, from)| crate::db::StoredItem {
                position: position as u32,
                source: (*from).into(),
                target: Some(format!("{from}-copy")),
                options: None,
                phase: crate::db::ItemPhase::Pending,
                stage_ino: None,
                snapshot: None,
                error: None,
            })
            .collect(),
    }
}

#[test]
fn interrupted_jobs_come_back_with_how_far_they_got() {
    let h = harness();
    h.queue.restore(vec![
        stored(
            "copy-1",
            Some(r#"{"v":1,"kind":"copy","maxConcurrency":null}"#),
            &["a/1", "a/2"],
        ),
        stored("copy-2", None, &["a/3"]),
    ]);

    let states = h.queue.list();
    assert_eq!(states.len(), 2);
    let first = &states[0];
    assert_eq!(first.status, JobStatus::Interrupted);
    assert!(first.can_resume);
    assert_eq!(first.progress.processed_bytes, 30);
    assert_eq!(first.progress.total_entries, 2);
    assert_eq!(first.created_at, 10);
    assert_eq!(first.finished_at, Some(20));
    // A job whose request wasn't kept shows, but can't resume.
    assert!(!states[1].can_resume);
    // Nothing is sent or written: the journal holds them as they are.
    assert!(h.sent.of("copy-1").is_empty());
    assert!(h.noted.of("copy-1").is_empty());
}

#[test]
fn an_interrupted_job_holds_no_disk_and_ignores_pause_and_cancel() {
    let h = harness();
    h.queue.restore(vec![stored(
        "copy-1",
        Some(r#"{"v":1,"kind":"copy"}"#),
        &["a/1"],
    )]);
    h.queue.pause("copy-1");
    h.queue.cancel("copy-1");
    assert_eq!(h.status("copy-1"), Some(JobStatus::Interrupted));

    let id = h.start("a/2");
    h.have_started(&["a/2"]);
    h.gates.release("a/2");
    h.reaches(&id, JobStatus::Completed);

    h.queue.dismiss("copy-1");
    assert_eq!(h.status("copy-1"), None);
    assert!(matches!(
        h.noted.of("copy-1").as_slice(),
        [Note::Dismissed { .. }]
    ));
}

#[test]
fn a_job_s_remotes_include_those_it_measures() {
    let measure = JobRequest::Measure(super::request::Measure {
        paths: vec!["remote://nas/films".to_string(), "/home".to_string()],
    });
    assert!(measure.paths().is_empty(), "a measure never waits its turn");
    assert_eq!(measure.remote_ids(), HashSet::from(["nas".to_string()]));

    let mut start = copying(&["remote://box/a"]);
    if let JobRequest::Copy(transfer) = &mut start.request {
        transfer.items[0].to = "remote://nas/a".to_string();
    }
    assert_eq!(
        start.request.remote_ids(),
        HashSet::from(["box".to_string(), "nas".to_string()])
    );
}

#[test]
fn unfinished_jobs_count_their_remotes_as_in_use() {
    let h = harness();
    let running = h.start("remote://nas/a");
    h.reaches(&running, JobStatus::Running);
    // The fake runner puts both in one place, so this one waits its turn.
    let paused = h.start("remote://box/b");
    h.reaches(&paused, JobStatus::Queued);
    h.queue.pause(&paused);
    h.reaches(&paused, JobStatus::Paused);
    assert_eq!(
        h.queue.remotes_in_use(),
        HashSet::from(["nas".to_string(), "box".to_string()])
    );

    h.gates.release("remote://nas/a");
    h.reaches(&running, JobStatus::Completed);
    assert_eq!(
        h.queue.remotes_in_use(),
        HashSet::from(["box".to_string()]),
        "a finished job uses nothing"
    );
    h.queue.cancel(&paused);
}

#[test]
fn a_running_job_keeps_its_remote_from_changing() {
    let h = harness();
    let running = h.start("remote://nas/a");
    h.reaches(&running, JobStatus::Running);

    for elsewhere in [false, true] {
        let error = h.queue.remote_free("nas", elsewhere).unwrap_err();
        assert_eq!(error.kind, ErrorKind::RemoteBusy);
        assert!(
            error.message.contains("Deleting remote://nas/a"),
            "{}",
            error.message
        );
    }
    assert!(
        h.queue.remote_free("nas_2", true).is_ok(),
        "another remote is free"
    );
    let mut ran = false;
    let refused = h.queue.while_remote_free("nas", false, || {
        ran = true;
        Ok(())
    });
    assert!(refused.is_err() && !ran, "the change never runs");

    h.gates.release("remote://nas/a");
    h.reaches(&running, JobStatus::Completed);
    assert!(h.queue.remote_free("nas", true).is_ok());
}

#[test]
fn a_waiting_job_stops_only_a_change_of_place() {
    let h = harness();
    let first = h.start("remote://box/a");
    h.reaches(&first, JobStatus::Running);
    // The fake runner puts both in one place, so this one waits its turn.
    let waiting = h.start("remote://nas/b");
    h.reaches(&waiting, JobStatus::Queued);
    h.queue.pause(&waiting);
    h.reaches(&waiting, JobStatus::Paused);

    assert!(
        h.queue.remote_free("nas", false).is_ok(),
        "new credentials are fine"
    );
    let error = h.queue.remote_free("nas", true).unwrap_err();
    assert_eq!(error.kind, ErrorKind::RemoteBusy);
    assert!(error.message.contains("waiting"), "{}", error.message);
    assert_eq!(
        h.queue.while_remote_free("nas", false, || Ok(7)).unwrap(),
        7
    );

    h.queue.cancel(&waiting);
    h.gates.release("remote://box/a");
    h.reaches(&first, JobStatus::Completed);
}

#[test]
fn interrupted_jobs_on_a_remote_that_moved_lose_resume_for_good() {
    const COPY: &str = r#"{"v":1,"kind":"copy","maxConcurrency":null}"#;
    let h = harness();
    h.queue.restore(vec![
        stored("on-nas", Some(COPY), &["remote://nas/a"]),
        stored("on-nas-2", Some(COPY), &["remote://nas_2/a"]),
    ]);
    let can_resume = |id: &str| h.queue.state(id).expect("listed").can_resume;
    assert!(can_resume("on-nas") && can_resume("on-nas-2"));

    h.queue.unresume_on("nas");

    assert!(!can_resume("on-nas"), "it can't resume");
    assert_eq!(
        h.status("on-nas"),
        Some(JobStatus::Interrupted),
        "but stays to dismiss"
    );
    assert!(can_resume("on-nas-2"), "another remote's job is left alone");
    assert!(h
        .noted
        .of("on-nas")
        .iter()
        .any(|note| matches!(note, Note::Unresumable { .. })));
    let deadline = Instant::now() + PATIENCE;
    while !h
        .gates
        .discarded
        .lock()
        .unwrap()
        .contains(&"on-nas".to_string())
    {
        assert!(Instant::now() < deadline, "what it left wasn't cleared up");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(block_on(h.queue.resume_interrupted("on-nas", None)).is_err());
}
