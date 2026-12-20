//! The job queue: the jobs the UI starts, each run once the disks and
//! servers it works on are free, with its state sent to the UI as it
//! changes.
//!
//! A job's places (see [`places`]) are the disks and servers it reads and
//! writes. A queued job starts when no running job, and no job queued
//! before it, shares a place with it; Start now and `immediate` skip the
//! wait. A paused job gives up its places, and once resumed waits its turn
//! again if they're taken.

mod cleanup;
mod journal;
mod places;
mod request;
mod resume;
mod retry;
mod run;
mod state;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures::future::BoxFuture;
use tokio::sync::oneshot;

pub use journal::{
    rebuilt, row_of, DbJournal, Journal, JournalChanged, NoJournal, Note, StoredKind,
    StoredRequest, TagsMoved,
};
pub use places::{places_of, Place};
pub use request::{
    Archive, Delete, Extract, FolderSync, JobKind, JobRequest, JobStart, Measure, Rename,
    RenameStep, Restore, Transfer,
};
pub use resume::{discard, resume, Kept};
pub use run::{execute, AppEmitter, AppRunner, JobChanged};
pub use state::{
    FailedItem, JobState, JobStatus, LeftItem, Outcome, Phase, RenameFailure, Renamed, StuckRename,
};

use super::{control, Control, Ended, JobCtx, Jobs, Meter, Positions, Seen, Signal, Sink};
use crate::db::{ItemPhase, JobFollowUp, StoredJob};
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

    /// Carries on with `request`, an interrupted job's, from what the
    /// journal `kept`. A stand-in runs it again.
    fn resume(
        &self,
        job: JobCtx,
        request: JobRequest,
        _kept: Arc<Kept>,
        sudo: Option<String>,
    ) -> BoxFuture<'static, Result<Outcome>> {
        self.run(job, request, sudo)
    }

    /// Clears up after the interrupted job `id`, dismissed: removes its
    /// stages, and puts back the names a batch rename had changed.
    fn discard(
        &self,
        _id: String,
        _request: JobRequest,
        _kept: Arc<Kept>,
    ) -> BoxFuture<'static, ()> {
        Box::pin(async {})
    }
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
    journal: Arc<dyn Journal>,
    /// The controls of jobs run outside the queue, such as searches, and
    /// requests for ids the queue hasn't seen yet.
    jobs: Jobs,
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
    /// Whether the journal holds it, so what it does is written there.
    journalled: bool,
    /// Whether it runs as root.
    as_root: bool,
    /// Whether it can carry on once interrupted: the journal kept what it
    /// needs to.
    resumable: bool,
    /// What the journal kept of it, while it's interrupted or resuming.
    kept: Option<Arc<Kept>>,
    /// Whether the run going on carries on from where it was interrupted.
    resuming: bool,
    /// Where its items sit in the journal, when the journal said so.
    positions: Option<Arc<Positions>>,
    /// The status and phase last sent, so each change is sent once.
    sent: Option<(JobStatus, Phase)>,
    waiters: Vec<oneshot::Sender<JobState>>,
}

impl Queue {
    pub fn new(
        runner: Arc<dyn Runner>,
        emitter: Arc<dyn Emitter>,
        journal: Arc<dyn Journal>,
        jobs: Jobs,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                board: Mutex::new(Board::default()),
                runner,
                emitter,
                journal,
                jobs,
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
        // Only this computer's items can run as root: a password sent with a
        // remote item would otherwise be dropped without a word.
        if sudo.is_some()
            && !start
                .request
                .paths()
                .iter()
                .all(|path| retry::is_local(path))
        {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Only items on this computer can be worked on as an administrator.",
            ));
        }
        let cleanup = matches!(start.request, JobRequest::Cleanup(_));
        if let JobRequest::Cleanup(c) = &start.request {
            if !crate::identity::DISK || sudo.is_some() {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    "Cleanup requires Phyle Disk and cannot run as root.",
                ));
            }
            c.validate()?;
        }
        let places = self.shared.runner.places(&start.request).await;
        let shared = &self.shared;
        let (id, created_at) = {
            let mut board = shared.lock();
            if board.closing {
                return Err(closing());
            }
            board.made += 1;
            let created_at = now();
            let id = format!(
                "{}-{}{:x}-{}",
                if cleanup {
                    "cleanup"
                } else {
                    start.request.kind().word()
                },
                if crate::identity::DISK { "disk-" } else { "" },
                created_at,
                board.made
            );
            (id, created_at)
        };

        // Written before the job can start, so whatever it does to disk is
        // in the journal first. One the journal couldn't take still runs,
        // but can't resume.
        let journalled = match journal::row_of(&id, &start, sudo.is_some(), created_at) {
            Some(row) => {
                let journal = shared.journal.clone();
                tauri::async_runtime::spawn_blocking(move || journal.write(Note::Begin(row)))
                    .await
                    .unwrap_or(false)
            }
            None => false,
        };
        if cleanup && !journalled {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Could not record the cleanup job. No files changed.",
            ));
        }

        let mut board = shared.lock();
        if board.closing {
            if journalled {
                shared.journal.note(Note::Status {
                    id,
                    status: JobStatus::Cancelled,
                    error: None,
                    follow_up: JobFollowUp::None,
                });
            }
            return Err(closing());
        }

        let control = Arc::new(Control::default());
        let as_root = sudo.is_some();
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
            as_root,
            created_at,
            finished_at: None,
            journalled,
            resumable: false,
            kept: None,
            resuming: false,
            positions: None,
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

    /// Takes in the jobs a quit or crash cut short, as the journal kept
    /// them, oldest first. They show as Interrupted until resumed or
    /// dismissed, and hold no disks or servers meanwhile.
    pub fn restore(&self, jobs: Vec<StoredJob>) {
        let mut board = self.shared.lock();
        let mut unresumable = Vec::new();
        for job in jobs {
            if board.position(&job.id).is_some() {
                continue;
            }
            let (request, resumable) = journal::shown(&job);
            let positions = Positions::new(
                job.items
                    .iter()
                    .map(|item| (item.position, item.source.clone(), item.target.clone())),
            );
            let kept = Kept {
                items: job.items,
                cursor: job.cursor,
            };
            let meter = Arc::new(Meter::default());
            let (processed, totals) = journal::progress_of(&job.progress);
            meter.restore(processed, totals);
            let finished_at = job.updated_at.max(job.created_at);
            board.entries.push(Entry {
                id: job.id,
                start: JobStart {
                    request,
                    label: job.label,
                    detail: job.detail,
                    immediate: false,
                },
                run: None,
                retrying: None,
                sudo: None,
                places: Vec::new(),
                status: JobStatus::Interrupted,
                phase: Phase::Working,
                started: false,
                control: Arc::default(),
                meter,
                error: None,
                outcome: None,
                created_at: u64::try_from(job.created_at).unwrap_or(0),
                finished_at: u64::try_from(finished_at).ok(),
                journalled: true,
                as_root: job.as_root,
                resumable,
                kept: Some(Arc::new(kept)),
                resuming: false,
                positions: Some(Arc::new(positions)),
                // Already in the journal as it is, so nothing is written.
                sent: Some((JobStatus::Interrupted, Phase::Working)),
                waiters: Vec::new(),
            });
            let entry = board.entries.last().expect("just pushed");
            if !entry.resumable {
                if let Some(kept) = &entry.kept {
                    unresumable.push((entry.id.clone(), entry.start.request.clone(), kept.clone()));
                }
            }
        }
        drop(board);

        // What a job that can't resume left is of no use: it goes now, and
        // the job stays listed until it's dismissed.
        if !unresumable.is_empty() {
            let runner = self.shared.runner.clone();
            tauri::async_runtime::spawn(async move {
                for (id, request, kept) in unresumable {
                    runner.discard(id, request, kept).await;
                }
            });
        }
    }

    /// The remotes that unfinished jobs work on: running, queued or paused,
    /// and not interrupted.
    pub fn remotes_in_use(&self) -> HashSet<String> {
        self.shared
            .lock()
            .entries
            .iter()
            .filter(|entry| !entry.status.is_finished())
            .flat_map(|entry| entry.start.request.remote_ids())
            .collect()
    }

    /// Refuses with [`ErrorKind::RemoteBusy`] while a job works on the remote
    /// `id`: one running, and, when `elsewhere` (the remote is to point at
    /// another place), one queued or paused too, so no job spans two
    /// servers.
    pub fn remote_free(&self, id: &str, elsewhere: bool) -> Result<()> {
        busy_on(&self.shared.lock(), id, elsewhere)
    }

    /// Runs `change` once no job holds the remote `id` as
    /// [`Queue::remote_free`] says, holding the queue so none starts
    /// meanwhile. `change` mustn't wait on the queue.
    pub fn while_remote_free<T>(
        &self,
        id: &str,
        elsewhere: bool,
        change: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let board = self.shared.lock();
        busy_on(&board, id, elsewhere)?;
        let changed = change();
        drop(board);
        changed
    }

    /// Takes Resume away from the interrupted jobs on the remote `id`, which
    /// now points somewhere else or is gone, and clears up what they left.
    /// They stay listed, to dismiss.
    pub fn unresume_on(&self, id: &str) {
        let shared = &self.shared;
        let mut board = shared.lock();
        let mut cleared = Vec::new();
        for entry in &mut board.entries {
            if entry.status == JobStatus::Interrupted
                && entry.resumable
                && entry.start.request.remote_ids().contains(id)
            {
                entry.resumable = false;
                shared.journal.note(Note::Unresumable {
                    id: entry.id.clone(),
                });
                shared.emitter.changed(&entry.state(false));
                if let Some(kept) = &entry.kept {
                    cleared.push((entry.id.clone(), entry.start.request.clone(), kept.clone()));
                }
            }
        }
        drop(board);
        if !cleared.is_empty() {
            let runner = shared.runner.clone();
            tauri::async_runtime::spawn(async move {
                for (id, request, kept) in cleared {
                    runner.discard(id, request, kept).await;
                }
            });
        }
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

        if entry.journalled {
            shared.journal.note(Note::Requeued {
                id: entry.id.clone(),
                items: journal::items_at(&entry.start.request, &again.request),
            });
        }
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
        let journal = &self.shared.journal;
        let mut discarding = None;
        board.entries.retain(|entry| {
            let gone = entry.id == id && entry.status.is_finished();
            if gone && entry.journalled {
                journal.note(Note::Dismissed {
                    id: entry.id.clone(),
                });
            }
            if gone && entry.status == JobStatus::Interrupted {
                if let Some(kept) = &entry.kept {
                    discarding = Some((entry.start.request.clone(), kept.clone()));
                }
            }
            !gone
        });
        drop(board);
        if let Some((request, kept)) = discarding {
            let work = self.shared.runner.discard(id.to_string(), request, kept);
            tauri::async_runtime::spawn(work);
        }
    }

    /// Carries on with the interrupted job `id`, in the same job, when its
    /// turn comes; a job that ran as root needs `sudo`, its password.
    /// What's left of it is worked out as it starts. A refused password
    /// leaves it interrupted.
    pub async fn resume_interrupted(&self, id: &str, sudo: Option<String>) -> Result<JobState> {
        self.resume_reviewed(id, sudo, None).await
    }

    pub async fn resume_reviewed(
        &self,
        id: &str,
        sudo: Option<String>,
        approved: Option<HashSet<String>>,
    ) -> Result<JobState> {
        let request = {
            let board = self.shared.lock();
            if board.closing {
                return Err(closing());
            }
            let index = board.position(id).ok_or_else(|| {
                Error::new(ErrorKind::Missing, "This job is no longer in the list.")
            })?;
            let entry = &board.entries[index];
            if entry.status != JobStatus::Interrupted || !entry.resumable || entry.kept.is_none() {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "Only a job that was interrupted can be resumed.",
                ));
            }
            let cleanup = matches!(entry.start.request, JobRequest::Cleanup(_));
            if cleanup != approved.is_some()
                || (cleanup && (!crate::identity::DISK || sudo.is_some()))
            {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "Review remaining cleanup work before continuing.",
                ));
            }
            if entry.as_root && sudo.is_none() {
                return Err(Error::new(
                    ErrorKind::SudoNeedsPassword,
                    "This job ran as an administrator, so it needs the password to resume.",
                ));
            }
            entry.start.request.clone()
        };
        let places = self.shared.runner.places(&request).await;

        let shared = &self.shared;
        let mut board = shared.lock();
        let index = board
            .position(id)
            .filter(|&index| board.entries[index].status == JobStatus::Interrupted)
            .ok_or_else(|| Error::new(ErrorKind::Missing, "This job is no longer in the list."))?;
        let entry = &mut board.entries[index];
        entry.places = places;
        entry.resuming = true;
        if let Some(approved) = approved {
            let kept = Arc::make_mut(entry.kept.as_mut().expect("interrupted job"));
            for item in &mut kept.items {
                if item.phase == ItemPhase::Pending && !approved.contains(&item.source) {
                    item.phase = ItemPhase::Skipped;
                }
            }
        }
        entry.run = None;
        entry.retrying = None;
        if sudo.is_some() {
            entry.sudo = sudo;
        }
        entry.status = JobStatus::Queued;
        entry.phase = Phase::Working;
        entry.started = false;
        entry.control = Arc::new(Control::default());
        entry.error = None;
        entry.finished_at = None;

        shared.schedule(&mut board);
        shared.flush(&mut board);
        Ok(board.entries[index].state(false))
    }

    pub fn cleanup_remaining(
        &self,
        id: &str,
    ) -> Option<(crate::disk::cleanup::Cleanup, Arc<Kept>)> {
        let board = self.shared.lock();
        let entry = &board.entries[board.position(id)?];
        if entry.status != JobStatus::Interrupted || !entry.resumable {
            return None;
        }
        let JobRequest::Cleanup(batch) = &entry.start.request else {
            return None;
        };
        Some((batch.clone(), entry.kept.clone()?))
    }

    /// Wait for earlier status changes without holding the queue or database lock.
    pub fn flush_journal(&self) -> Result<()> {
        if self.shared.journal.flush() {
            Ok(())
        } else {
            Err(Error::new(
                ErrorKind::Db,
                "Couldn't save pending job changes.",
            ))
        }
    }

    /// A busy or failed shutdown leaves recovery to this build on restart.
    pub fn finish_journal(&self, within: Duration) -> bool {
        self.halt();
        let settled = self
            .shared
            .lock()
            .entries
            .iter()
            .all(|entry| entry.status.is_finished() || entry.status == JobStatus::Paused);
        self.shared.journal.finish(within) && settled
    }

    /// The job `id`, without its outcome.
    pub fn state(&self, id: &str) -> Option<JobState> {
        let board = self.shared.lock();
        board
            .position(id)
            .map(|index| board.entries[index].state(false))
    }

    /// How many jobs are going or waiting their turn, but for measuring
    /// sizes, which a quit loses nothing by.
    pub fn active_count(&self) -> usize {
        self.shared
            .lock()
            .entries
            .iter()
            .filter(|entry| {
                !entry.status.is_finished() && entry.start.request.kind() != JobKind::Measure
            })
            .count()
    }

    /// Whether [`Queue::halt`] was called.
    pub fn is_closing(&self) -> bool {
        self.shared.lock().closing
    }

    /// Stops everything as Phyle quits, the way a crash would, without
    /// waiting: nothing more starts, and every job going is asked to pause
    /// so its work stops writing. What the journal holds is for the caller
    /// to flush; the next start shows the jobs as interrupted, to resume.
    pub fn halt(&self) {
        let shared = &self.shared;
        let mut board = shared.lock();
        board.closing = true;
        for entry in &mut board.entries {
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
        }
        shared.flush(&mut board);
    }

    /// Clears up after each job in `stranded`, which a crash cut short as
    /// it was cancelling, then forgets its items.
    pub fn clear_up(&self, stranded: Vec<StoredJob>) {
        let runner = self.shared.runner.clone();
        let journal = self.shared.journal.clone();
        tauri::async_runtime::spawn(async move {
            for job in stranded {
                let (request, _) = journal::shown(&job);
                let kept = Kept {
                    items: job.items,
                    cursor: job.cursor,
                };
                runner
                    .discard(job.id.clone(), request, Arc::new(kept))
                    .await;
                journal.note(Note::Forget { id: job.id });
            }
        });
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

/// The refusal while a job on the remote `id` stops it changing: see
/// [`Queue::remote_free`].
fn busy_on(board: &Board, id: &str, elsewhere: bool) -> Result<()> {
    for entry in &board.entries {
        let running = entry.status.holds_places();
        let waiting = matches!(entry.status, JobStatus::Queued | JobStatus::Paused);
        if !(running || (elsewhere && waiting)) || !entry.start.request.remote_ids().contains(id) {
            continue;
        }
        let label = entry.start.label.trim();
        let job = if label.is_empty() {
            "the job on it".to_string()
        } else {
            format!("“{label}”")
        };
        let message = if running {
            format!("Wait for {job} to finish first.")
        } else {
            format!("{job} is waiting to use it. Let it finish or cancel it first.")
        };
        return Err(Error::new(ErrorKind::RemoteBusy, upper_first(&message)));
    }
    Ok(())
}

fn upper_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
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
        let positions = entry
            .positions
            .clone()
            .unwrap_or_else(|| Arc::new(journal::positions(&entry.start.request)));
        let job = JobCtx::queued(
            entry.id.clone(),
            entry.control.clone(),
            entry.meter.clone(),
            sink,
        )
        .with_positions(positions);
        let request = entry
            .run
            .clone()
            .unwrap_or_else(|| entry.start.request.clone());
        let work = match (&entry.kept, entry.resuming) {
            (Some(kept), true) => {
                self.runner
                    .resume(job, request, kept.clone(), entry.sudo.clone())
            }
            _ => self.runner.run(job, request, entry.sudo.clone()),
        };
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
        board.forget_old(self.journal.as_ref());
        self.schedule(&mut board);
        self.flush(&mut board);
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
            (Some(positions), Some(previous), Some(_)) => own
                .as_ref()
                .map(|own| retry::merged(previous, positions, own)),
            _ => own.clone(),
        };
        let own = if retrying.is_some() && error.as_ref().is_some_and(is_password_problem) {
            None
        } else {
            own
        };

        // A resume sudo refused the password for changed nothing either: the
        // job stays interrupted, to be resumed with the right one.
        let resuming = std::mem::take(&mut entry.resuming);
        let refusal = error.clone().filter(is_password_problem).or_else(|| {
            own.as_ref()
                .and_then(retry::report_of)
                .and_then(password_refused)
        });
        if let (true, Some(refusal)) = (resuming, refusal) {
            entry.status = JobStatus::Interrupted;
            entry.phase = Phase::Working;
            entry.error = Some(refusal);
            entry.places = Vec::new();
            entry.finished_at = Some(now());
            let state = entry.state(false);
            for waiter in entry.waiters.drain(..) {
                let _ = waiter.send(state.clone());
            }
            return;
        }
        let kept = if resuming { entry.kept.take() } else { None };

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

        // A resumed run cancelled before it reached an item leaves that
        // item's stage from the crash, so it's cleared up. A batch rename
        // has put its names back by now, so it has nothing to clear.
        let cleanup = kept.filter(|_| {
            status == JobStatus::Cancelled && !matches!(entry.start.request, JobRequest::Rename(_))
        });

        // A batch rename's tags move once every step is done.
        if let (JobStatus::Completed, JobRequest::Rename(rename)) = (status, &entry.start.request) {
            let moves = rename.moves();
            if !moves.is_empty() {
                self.journal.note(Note::MoveTags { moves });
            }
        }

        // The finishing event carries what this run did, a retry's own report.
        let state = JobState {
            outcome: own,
            ..entry.state(false)
        };
        if entry.journalled {
            self.journal.note(Note::Status {
                id: entry.id.clone(),
                status,
                error: entry.error.as_ref().map(|error| error.message.clone()),
                follow_up: if state.can_retry || state.can_retry_as_root {
                    JobFollowUp::Retry
                } else if cleanup.is_some() {
                    JobFollowUp::Cleanup
                } else {
                    JobFollowUp::None
                },
            });
        }
        if let Some(kept) = cleanup {
            let id = entry.id.clone();
            let work = self
                .runner
                .discard(id.clone(), entry.start.request.clone(), kept);
            let journal = self.journal.clone();
            tauri::async_runtime::spawn(async move {
                work.await;
                journal.note(Note::Forget { id });
            });
        }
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

    /// Sends the state of each job whose status or phase changed, and
    /// writes a changed status to the journal.
    fn flush(&self, board: &mut Board) {
        for entry in &mut board.entries {
            let now = (entry.status, entry.phase);
            if entry.sent == Some(now) {
                continue;
            }
            let was = entry.sent.map(|(status, _)| status);
            entry.sent = Some(now);
            if entry.journalled && was != Some(entry.status) {
                self.journal.note(Note::Status {
                    id: entry.id.clone(),
                    status: entry.status,
                    error: None,
                    follow_up: JobFollowUp::None,
                });
            }
            self.emitter.changed(&entry.state(false));
        }
    }
}

impl Sink for Shared {
    fn progressed(&self, id: &str) {
        let board = self.lock();
        if let Some(index) = board.position(id) {
            let entry = &board.entries[index];
            if !entry.status.is_finished() {
                let state = entry.state(false);
                if entry.journalled {
                    if let Ok(progress) = serde_json::to_value(&state.progress) {
                        self.journal.note(Note::Progress {
                            id: entry.id.clone(),
                            progress,
                        });
                    }
                }
                self.emitter.changed(&state);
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

    /// Notes the item's phase, and for a move that put it in place, moves
    /// its tag along in the same commit. The tag moves even when the job
    /// isn't in the journal.
    fn item(&self, id: &str, ended: Ended<'_>) {
        let (journalled, moves) = {
            let board = self.lock();
            let Some(index) = board.position(id) else {
                return;
            };
            let entry = &board.entries[index];
            (
                entry.journalled,
                entry.start.request.kind() == JobKind::Move,
            )
        };
        if journalled {
            self.journal.note(Note::Items {
                id: id.to_string(),
                phases: vec![(ended.position, ended.phase, ended.error)],
            });
        }
        if let (true, ItemPhase::Done, Some(to)) = (moves, ended.phase, ended.to) {
            self.journal.note(Note::MoveTags {
                moves: vec![(ended.from.to_string(), to.to_string())],
            });
        }
    }

    fn placing(&self, id: &str, position: u32, stage_ino: u64, snapshot: String) -> bool {
        if !self.journalled(id) {
            return false;
        }
        self.journal.write(Note::Placing {
            id: id.to_string(),
            position,
            stage_ino,
            snapshot,
        })
    }

    fn cursor(&self, id: &str, cursor: String) -> bool {
        if !self.journalled(id) {
            return false;
        }
        self.journal.write(Note::Cursor {
            id: id.to_string(),
            cursor,
        })
    }
}

impl Shared {
    /// Whether job `id` has a row in the journal to write to.
    fn journalled(&self, id: &str) -> bool {
        let board = self.lock();
        board
            .position(id)
            .is_some_and(|index| board.entries[index].journalled)
    }
}

impl Board {
    fn position(&self, id: &str) -> Option<usize> {
        self.entries.iter().position(|entry| entry.id == id)
    }

    /// Forgets the oldest finished jobs beyond [`KEEP_FINISHED`]. An
    /// interrupted job stays until it's resumed or dismissed.
    fn forget_old(&mut self, journal: &dyn Journal) {
        let forgettable =
            |entry: &Entry| entry.status.is_finished() && entry.status != JobStatus::Interrupted;
        let finished = self
            .entries
            .iter()
            .filter(|entry| forgettable(entry))
            .count();
        let mut extra = finished.saturating_sub(KEEP_FINISHED);
        self.entries.retain(|entry| {
            if extra > 0 && forgettable(entry) {
                // Once the request leaves the queue, neither retry is possible.
                if entry.journalled && entry.status == JobStatus::Failed {
                    journal.note(Note::Dismissed {
                        id: entry.id.clone(),
                    });
                }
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
            can_resume: self.status == JobStatus::Interrupted && self.resumable,
            as_root: self.as_root,
        }
    }
}

fn closing() -> Error {
    Error::new(
        ErrorKind::Cancelled,
        "Phyle is closing, so the job wasn't started.",
    )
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
