//! The job queue: the jobs the UI starts, each run once the disks and
//! servers it works on are free, with its state sent to the UI as it
//! changes.
//!
//! A job's places (see [`places`]) are the disks and servers it reads and
//! writes. A queued job starts when no running job, and no job queued
//! before it, shares a place with it; Start now and `immediate` skip the
//! wait. A paused job gives up its places, and once resumed waits its turn
//! again if they're taken.

mod places;
mod request;
mod retry;
mod run;
mod state;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::future::BoxFuture;
use tokio::sync::{oneshot, Notify};

pub use places::{places_of, Place};
pub use request::{
    Archive, Delete, Extract, FolderSync, JobKind, JobRequest, JobStart, Measure, Rename,
    RenameStep, Restore, Transfer,
};
pub use run::{execute, AppEmitter, AppRunner, JobChanged};
pub use state::{
    FailedItem, JobState, JobStatus, LeftItem, Outcome, Phase, RenameFailure, Renamed, StuckRename,
};

use super::{control, Control, JobCtx, Jobs, Meter, Seen, Signal, Sink};
use crate::error::{Error, ErrorKind, Result};
use crate::model::BatchReport;

/// How many finished jobs are kept, for the UI to list and retry, before
/// the oldest are forgotten.
const KEEP_FINISHED: usize = 100;

/// What runs a job's request: the app's own runner, or a stand-in in tests.
pub trait Runner: Send + Sync + 'static {
    /// The places `request` works on.
    fn places<'a>(&'a self, request: &'a JobRequest) -> BoxFuture<'a, Vec<Place>>;

    /// Does what `request` asks, as `job`.
    fn run(
        &self,
        job: JobCtx,
        request: JobRequest,
        sudo: Option<String>,
    ) -> BoxFuture<'static, Result<Outcome>>;
}

/// Where a job's state goes when it changes: the UI, or a list in tests.
pub trait Emitter: Send + Sync + 'static {
    fn changed(&self, state: &JobState);
}

/// The jobs, queued, running and finished.
#[derive(Clone)]
pub struct Queue {
    shared: Arc<Shared>,
}

struct Shared {
    board: Mutex<Board>,
    runner: Arc<dyn Runner>,
    emitter: Arc<dyn Emitter>,
    /// The controls of jobs run outside the queue, such as searches, and
    /// requests for ids the queue hasn't seen yet.
    jobs: Jobs,
    /// Woken each time a job finishes.
    settled: Notify,
}

#[derive(Default)]
struct Board {
    /// Oldest first, which is the order queued jobs take their turns in.
    entries: Vec<Entry>,
    made: u64,
    /// Set when the app is closing: nothing more starts.
    closing: bool,
}

struct Entry {
    id: String,
    start: JobStart,
    /// What the run going on does, when it's a retry of some items.
    run: Option<JobRequest>,
    /// Where a retry's items sit in the job's report.
    retrying: Option<Vec<usize>>,
    /// Kept only in memory, for this job.
    sudo: Option<String>,
    places: Vec<Place>,
    status: JobStatus,
    phase: Phase,
    /// Whether its work was started; a paused job may wait its turn again.
    started: bool,
    control: Arc<Control>,
    meter: Arc<Meter>,
    error: Option<Error>,
    outcome: Option<Outcome>,
    created_at: u64,
    finished_at: Option<u64>,
    /// The status and phase last sent, so each change is sent once.
    sent: Option<(JobStatus, Phase)>,
    waiters: Vec<oneshot::Sender<JobState>>,
}

impl Queue {
    pub fn new(runner: Arc<dyn Runner>, emitter: Arc<dyn Emitter>, jobs: Jobs) -> Self {
        Self {
            shared: Arc::new(Shared {
                board: Mutex::new(Board::default()),
                runner,
                emitter,
                jobs,
                settled: Notify::new(),
            }),
        }
    }

    /// Adds a job, returning its state: running, or queued behind a job on
    /// one of its disks or servers.
    pub async fn start(&self, start: JobStart, sudo: Option<String>) -> Result<JobState> {
        let (state, _) = self.add(start, sudo, false).await?;
        Ok(state)
    }

    /// Adds a job and waits for it to finish.
    pub async fn run(&self, start: JobStart, sudo: Option<String>) -> Result<JobState> {
        let (_, finished) = self.add(start, sudo, true).await?;
        match finished {
            Some(finished) => finished.await.map_err(|_| ended_unsaid()),
            None => Err(ended_unsaid()),
        }
    }

    async fn add(
        &self,
        start: JobStart,
        sudo: Option<String>,
        wait: bool,
    ) -> Result<(JobState, Option<oneshot::Receiver<JobState>>)> {
        let places = self.shared.runner.places(&start.request).await;
        let shared = &self.shared;
        let mut board = shared.lock();

        if board.closing {
            return Err(Error::new(
                ErrorKind::Cancelled,
                "Phyle is closing, so the job wasn't started.",
            ));
        }

        board.made += 1;
        let id = format!("{}-{:x}-{}", start.request.kind().word(), now(), board.made);

        let control = Arc::new(Control::default());
        let mut entry = Entry {
            id: id.clone(),
            start,
            run: None,
            retrying: None,
            sudo,
            places,
            status: JobStatus::Queued,
            phase: Phase::Working,
            started: false,
            control: control.clone(),
            meter: Arc::default(),
            error: None,
            outcome: None,
            created_at: now(),
            finished_at: None,
            sent: None,
            waiters: Vec::new(),
        };
        let finished = wait.then(|| {
            let (sender, receiver) = oneshot::channel();
            entry.waiters.push(sender);
            receiver
        });
        let immediate = entry.start.immediate;
        board.entries.push(entry);
        let index = board.entries.len() - 1;

        if immediate {
            shared.launch(&mut board, index);
        }
        shared.schedule(&mut board);
        shared.flush(&mut board);

        let state = board
            .position(&id)
            .map(|index| board.entries[index].state(false))
            .ok_or_else(ended_unsaid)?;
        Ok((state, finished))
    }

    /// Every job the queue holds, oldest first, without their outcomes.
    pub fn list(&self) -> Vec<JobState> {
        self.shared
            .lock()
            .entries
            .iter()
            .map(|entry| entry.state(false))
            .collect()
    }

    /// Asks a job to pause. A queued job is paused at once; a running one
    /// shows Pausing until its work stops, then gives up its turn. An id
    /// the queue doesn't hold is passed to the jobs it doesn't run.
    pub fn pause(&self, id: &str) {
        self.change(id, Signal::Pause, |shared, board, index| {
            let entry = &mut board.entries[index];
            match entry.status {
                JobStatus::Queued => {
                    entry.control.pause();
                    entry.status = JobStatus::Paused;
                }
                JobStatus::Running => {
                    entry.control.pause();
                    entry.status = if entry.control.is_parked() {
                        JobStatus::Paused
                    } else {
                        JobStatus::Pausing
                    };
                }
                _ => {}
            }
            shared.schedule(board);
        });
    }

    /// Lifts a pause: the job carries on at once if its places are free,
    /// or waits its turn.
    pub fn resume(&self, id: &str) {
        self.change(id, Signal::Run, |shared, board, index| {
            let entry = &mut board.entries[index];
            match entry.status {
                // Its work stays stopped until its turn comes.
                JobStatus::Paused => {
                    if !entry.started {
                        entry.control.resume();
                    }
                    entry.status = JobStatus::Queued;
                }
                JobStatus::Pausing => {
                    entry.control.resume();
                    entry.status = JobStatus::Running;
                }
                _ => {}
            }
            shared.schedule(board);
        });
    }

    /// Cancels a job. One that never started ends at once; a started one
    /// shows Cancelling while its work stops and cleans up.
    pub fn cancel(&self, id: &str) {
        self.change(id, Signal::Cancel, |shared, board, index| {
            let entry = &mut board.entries[index];
            if entry.status.is_finished() || entry.status == JobStatus::Cancelling {
                return;
            }
            entry.control.cancel();
            if entry.started {
                entry.status = JobStatus::Cancelling;
            } else {
                shared.finish_at(board, index, Err(control::cancelled(None)));
                shared.schedule(board);
            }
        });
        self.shared.settled.notify_waiters();
    }

    /// Runs a failed job's items again, in the same job: those it left
    /// untouched or, with a sudo password, those denied access, as root.
    /// It waits its turn like a new job. Each item's new outcome goes back
    /// in its place in the job's report; the event that finishes the retry
    /// carries the retry's own report.
    pub fn retry(&self, id: &str, sudo: Option<String>) -> Result<JobState> {
        let shared = &self.shared;
        let mut board = shared.lock();
        if board.closing {
            return Err(Error::new(
                ErrorKind::Cancelled,
                "Phyle is closing, so the job wasn't tried again.",
            ));
        }
        let index = board
            .position(id)
            .ok_or_else(|| Error::new(ErrorKind::Missing, "This job is no longer in the list."))?;

        let entry = &mut board.entries[index];
        if entry.status != JobStatus::Failed {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Only a job that failed can be tried again.",
            ));
        }
        let again = retry::again(&entry.start.request, entry.outcome.as_ref(), sudo.is_some())?;

        entry.run = Some(again.request);
        entry.retrying = Some(again.positions);
        if sudo.is_some() {
            entry.sudo = sudo;
        }
        entry.status = JobStatus::Queued;
        entry.phase = Phase::Working;
        entry.started = false;
        entry.control = Arc::new(Control::default());
        entry.meter = Arc::default();
        entry.error = None;
        entry.finished_at = None;

        shared.schedule(&mut board);
        shared.flush(&mut board);
        Ok(board.entries[index].state(false))
    }

    /// Starts a queued job now, sharing its places with whatever holds them.
    pub fn start_now(&self, id: &str) {
        let shared = &self.shared;
        let mut board = shared.lock();
        if let Some(index) = board.position(id) {
            if board.entries[index].status == JobStatus::Queued {
                shared.launch(&mut board, index);
            }
            shared.schedule(&mut board);
            shared.flush(&mut board);
        }
    }

    /// Forgets a finished job. A job still going stays.
    pub fn dismiss(&self, id: &str) {
        let mut board = self.shared.lock();
        board
            .entries
            .retain(|entry| entry.id != id || !entry.status.is_finished());
    }

    /// The job `id`, without its outcome.
    pub fn state(&self, id: &str) -> Option<JobState> {
        let board = self.shared.lock();
        board
            .position(id)
            .map(|index| board.entries[index].state(false))
    }

    /// Whether any job's work is going.
    pub fn is_busy(&self) -> bool {
        self.shared
            .lock()
            .entries
            .iter()
            .any(|entry| entry.started && !entry.status.is_finished())
    }

    /// Whether [`Queue::shutdown`] was called.
    pub fn is_closing(&self) -> bool {
        self.shared.lock().closing
    }

    /// Stops everything as the app closes: nothing more starts, every job
    /// is cancelled, and this waits up to `grace` for the work going to
    /// stop and clean up.
    pub async fn shutdown(&self, grace: Duration) {
        {
            let mut board = self.shared.lock();
            board.closing = true;
            for entry in &board.entries {
                if !entry.status.is_finished() {
                    entry.control.cancel();
                }
            }
        }

        let deadline = tokio::time::Instant::now() + grace;
        loop {
            let settled = self.shared.settled.notified();
            if !self.is_busy() {
                return;
            }
            if tokio::time::timeout_at(deadline, settled).await.is_err() {
                return;
            }
        }
    }

    /// Runs `change` on the job `id` and sends what changed; an id the
    /// queue doesn't hold gets `signal` through the other jobs' controls.
    fn change<F>(&self, id: &str, signal: Signal, change: F)
    where
        F: FnOnce(&Arc<Shared>, &mut Board, usize),
    {
        let shared = &self.shared;
        let mut board = shared.lock();
        let Some(index) = board.position(id) else {
            drop(board);
            match signal {
                Signal::Pause => shared.jobs.pause(id),
                Signal::Run => shared.jobs.resume(id),
                Signal::Cancel => shared.jobs.cancel(id),
            }
            return;
        };
        change(shared, &mut board, index);
        shared.flush(&mut board);
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts the queued job at `index`, or lets its paused work carry on.
    fn launch(self: &Arc<Self>, board: &mut Board, index: usize) {
        let entry = &mut board.entries[index];
        entry.status = JobStatus::Running;
        if entry.started {
            entry.control.resume();
            return;
        }
        entry.started = true;

        let sink: Arc<dyn Sink> = self.clone();
        let job = JobCtx::queued(
            entry.id.clone(),
            entry.control.clone(),
            entry.meter.clone(),
            sink,
        );
        let request = entry
            .run
            .clone()
            .unwrap_or_else(|| entry.start.request.clone());
        let work = self.runner.run(job, request, entry.sudo.clone());
        let mut seen = entry.control.watch();
        let id = entry.id.clone();
        let shared = self.clone();

        tauri::async_runtime::spawn(async move {
            let watching = {
                let shared = shared.clone();
                let id = id.clone();
                tauri::async_runtime::spawn(async move {
                    while seen.changed().await.is_ok() {
                        let now = *seen.borrow_and_update();
                        shared.saw(&id, now);
                    }
                })
            };
            let result = match tauri::async_runtime::spawn(work).await {
                Ok(result) => result,
                Err(error) => Err(Error::new(
                    ErrorKind::TaskJoin,
                    format!("The job stopped unexpectedly: {error}"),
                )),
            };
            watching.abort();
            shared.finished(&id, result);
        });
    }

    /// A job's control changed: a worker stopping for a pause makes the
    /// job Paused, and gives up its places.
    fn saw(self: &Arc<Self>, id: &str, seen: Seen) {
        let mut board = self.lock();
        let Some(index) = board.position(id) else {
            return;
        };
        let entry = &mut board.entries[index];
        if seen.parked && seen.signal == Signal::Pause && entry.status == JobStatus::Pausing {
            entry.status = JobStatus::Paused;
            self.schedule(&mut board);
            self.flush(&mut board);
        }
    }

    fn finished(self: &Arc<Self>, id: &str, result: Result<Outcome>) {
        let mut board = self.lock();
        if let Some(index) = board.position(id) {
            self.finish_at(&mut board, index, result);
        }
        board.forget_old();
        self.schedule(&mut board);
        self.flush(&mut board);
        drop(board);
        self.settled.notify_waiters();
    }

    /// Ends the job at `index` with `result`, sending its state with its
    /// outcome, once.
    fn finish_at(&self, board: &mut Board, index: usize, result: Result<Outcome>) {
        let entry = &mut board.entries[index];
        let (own, mut error) = match result {
            Ok(outcome) => (Some(outcome), None),
            Err(mut error) => match error.batch.take() {
                Some(report) => (Some(Outcome::Batch { report }), Some(error)),
                None => (None, Some(error)),
            },
        };

        // A retry's items go back in their places. One that sudo refused
        // the password for changed nothing, and leaves the job as it was,
        // with the refusal as its error so the password can be asked again.
        let retrying = entry.retrying.take();
        entry.run = None;
        let refused = own
            .as_ref()
            .and_then(retry::report_of)
            .and_then(password_refused);
        let outcome = match (
            &retrying,
            &entry.outcome,
            own.as_ref().and_then(retry::report_of),
        ) {
            (Some(_), Some(previous), _) if refused.is_some() => {
                error = refused;
                Some(previous.clone())
            }
            (Some(positions), Some(previous), Some(report)) => {
                Some(retry::merged(previous, positions, report))
            }
            _ => own.clone(),
        };
        let own = if retrying.is_some() && error.as_ref().is_some_and(is_password_problem) {
            None
        } else {
            own
        };

        let cancelled = error
            .as_ref()
            .is_some_and(|error| error.kind == ErrorKind::Cancelled)
            || outcome.as_ref().is_some_and(Outcome::was_cancelled);
        let failed = error.is_some()
            || outcome
                .as_ref()
                .is_some_and(|outcome| outcome.failures() > 0);
        let status = if cancelled {
            JobStatus::Cancelled
        } else if failed {
            JobStatus::Failed
        } else {
            JobStatus::Completed
        };

        entry.error = match status {
            JobStatus::Failed => error.or_else(|| outcome.as_ref().and_then(Outcome::problem)),
            _ => None,
        };
        entry.outcome = outcome;
        entry.status = status;
        entry.phase = Phase::Working;
        entry.finished_at = Some(now());

        // The finishing event carries what this run did, a retry's own report.
        let state = JobState {
            outcome: own,
            ..entry.state(false)
        };
        entry.sent = Some((entry.status, entry.phase));
        self.emitter.changed(&state);
        for waiter in entry.waiters.drain(..) {
            let _ = waiter.send(state.clone());
        }
    }

    /// Starts each queued job whose turn has come: none of its places is
    /// held by a running job, or wanted by a job queued before it.
    fn schedule(self: &Arc<Self>, board: &mut Board) {
        if board.closing {
            return;
        }

        let mut taken = board
            .entries
            .iter()
            .filter(|entry| entry.status.holds_places())
            .flat_map(|entry| entry.places.iter().cloned())
            .collect::<HashSet<_>>();

        for index in 0..board.entries.len() {
            let entry = &board.entries[index];
            if entry.status != JobStatus::Queued {
                continue;
            }
            let free = entry.places.iter().all(|place| !taken.contains(place));
            taken.extend(entry.places.iter().cloned());
            if free {
                self.launch(board, index);
            }
        }
    }

    /// Sends the state of each job whose status or phase changed.
    fn flush(&self, board: &mut Board) {
        for entry in &mut board.entries {
            let now = (entry.status, entry.phase);
            if entry.sent != Some(now) {
                entry.sent = Some(now);
                self.emitter.changed(&entry.state(false));
            }
        }
    }
}

impl Sink for Shared {
    fn progressed(&self, id: &str) {
        let board = self.lock();
        if let Some(index) = board.position(id) {
            let entry = &board.entries[index];
            if !entry.status.is_finished() {
                self.emitter.changed(&entry.state(false));
            }
        }
    }

    fn phase(&self, id: &str, phase: Phase) {
        let mut board = self.lock();
        if let Some(index) = board.position(id) {
            board.entries[index].phase = phase;
        }
        self.flush(&mut board);
    }
}

impl Board {
    fn position(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.id == id)
    }

    /// Forgets the oldest finished jobs beyond [`KEEP_FINISHED`].
    fn forget_old(&mut self) {
        let finished = self
            .entries
            .iter()
            .filter(|entry| entry.status.is_finished())
            .count();
        let mut extra = finished.saturating_sub(KEEP_FINISHED);
        self.entries.retain(|entry| {
            if extra > 0 && entry.status.is_finished() {
                extra -= 1;
                false
            } else {
                true
            }
        });
    }
}

/// The first error of a report whose items sudo refused the password for.
fn password_refused(report: &BatchReport) -> Option<Error> {
    report
        .items
        .iter()
        .flat_map(|item| &item.errors)
        .find(|error| {
            matches!(
                error.kind,
                ErrorKind::SudoRejected | ErrorKind::SudoNeedsPassword
            )
        })
        .map(|error| Error::new(error.kind, error.message.clone()).with_path(error.path.clone()))
}

fn is_password_problem(error: &Error) -> bool {
    matches!(
        error.kind,
        ErrorKind::SudoRejected | ErrorKind::SudoNeedsPassword
    )
}

impl Entry {
    fn state(&self, with_outcome: bool) -> JobState {
        JobState {
            id: self.id.clone(),
            kind: self.start.request.kind(),
            label: self.start.label.clone(),
            detail: self.start.detail.clone(),
            status: self.status,
            phase: self.phase,
            progress: self.meter.snapshot(),
            failures: self.outcome.as_ref().map_or(0, Outcome::failures),
            error: self.error.clone(),
            outcome: if with_outcome {
                self.outcome.clone()
            } else {
                None
            },
            created_at: self.created_at,
            finished_at: self.finished_at,
            failed: if self.status.is_finished() {
                self.outcome
                    .as_ref()
                    .map_or_else(Vec::new, Outcome::failed_items)
            } else {
                Vec::new()
            },
            can_retry: self.status == JobStatus::Failed
                && retry::can_retry(&self.start.request, self.outcome.as_ref()),
            can_retry_as_root: self.status == JobStatus::Failed
                && retry::again(&self.start.request, self.outcome.as_ref(), true).is_ok(),
        }
    }
}

fn ended_unsaid() -> Error {
    Error::new(ErrorKind::TaskJoin, "The job ended without saying how.")
}

/// Milliseconds since the Unix epoch.
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
        })
}
