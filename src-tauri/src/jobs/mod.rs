//! Long-running jobs: the registry the UI cancels, pauses and resumes them
//! through, the context a job runs with, its progress events, and the helper
//! that moves blocking work off the async runtime.

use std::collections::HashMap;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::AppHandle;

use crate::copier::Placing;
use crate::db::ItemPhase;
use crate::error::{Error, ErrorKind, Result};
use crate::model::{ItemReport, ItemStatus, Progress};
use crate::transfer::Snapshot;

pub mod control;
mod meter;
pub mod queue;

pub use control::{Control, Seen, Signal};
pub use meter::Meter;
pub use queue::{JobStatus, Phase, Queue};

/// The least time between two progress reports of one job.
const REPORT_EVERY: Duration = Duration::from_millis(100);

/// The meter slot [`JobCtx::progress`] feeds; workers running side by side
/// feed slots counted from zero.
const MAIN_SLOT: usize = usize::MAX;

/// How long a cancel or pause for a job that isn't running yet is kept, for
/// the race where the UI cancels a job before its command starts it.
const EARLY_KEEP: Duration = Duration::from_secs(30);

/// The controls of the running jobs, by id. A request for a job that isn't
/// running yet waits [`EARLY_KEEP`] for it.
#[derive(Clone)]
pub struct Jobs {
    registry: Arc<Mutex<Registry>>,
}

impl Default for Jobs {
    fn default() -> Self {
        Self::keeping_early(EARLY_KEEP)
    }
}

struct Registry {
    running: HashMap<String, Running>,
    early: HashMap<String, (Signal, Instant)>,
    early_keep: Duration,
}

struct Running {
    control: Arc<Control>,
    attached: usize,
}

impl Jobs {
    /// A registry that keeps early requests for `early_keep`.
    pub fn keeping_early(early_keep: Duration) -> Self {
        Self {
            registry: Arc::new(Mutex::new(Registry {
                running: HashMap::new(),
                early: HashMap::new(),
                early_keep,
            })),
        }
    }

    pub fn cancel(&self, id: &str) {
        self.request(id, Signal::Cancel);
    }

    pub fn pause(&self, id: &str) {
        self.request(id, Signal::Pause);
    }

    /// Lifts a pause. A cancel stays in effect.
    pub fn resume(&self, id: &str) {
        self.request(id, Signal::Run);
    }

    /// The control of the running job `id`.
    pub fn control(&self, id: &str) -> Option<Arc<Control>> {
        self.lock()
            .running
            .get(id)
            .map(|running| running.control.clone())
    }

    /// Registers a job as running until the returned attachment drops,
    /// taking any request that arrived before it. Attaching an id that is
    /// running already shares its control.
    pub fn attach(&self, id: &str) -> Attachment {
        let mut registry = self.lock();
        registry.forget_stale();
        let early = registry.early.remove(id).map(|(signal, _)| signal);

        let running = registry
            .running
            .entry(id.to_string())
            .or_insert_with(|| Running {
                control: Arc::new(Control::default()),
                attached: 0,
            });
        running.attached += 1;
        let control = running.control.clone();
        drop(registry);

        match early {
            Some(Signal::Cancel) => control.cancel(),
            Some(Signal::Pause) => control.pause(),
            Some(Signal::Run) | None => {}
        }

        Attachment {
            jobs: self.clone(),
            id: id.to_string(),
            control,
        }
    }

    fn detach(&self, id: &str) {
        let mut registry = self.lock();
        if let Some(running) = registry.running.get_mut(id) {
            running.attached -= 1;
            if running.attached == 0 {
                registry.running.remove(id);
            }
        }
    }

    fn request(&self, id: &str, signal: Signal) {
        let mut registry = self.lock();
        registry.forget_stale();

        if let Some(running) = registry.running.get(id) {
            let control = running.control.clone();
            drop(registry);
            match signal {
                Signal::Cancel => control.cancel(),
                Signal::Pause => control.pause(),
                Signal::Run => control.resume(),
            }
            return;
        }

        let kept = registry.early.get(id).map(|(signal, _)| *signal);
        match (kept, signal) {
            (Some(Signal::Cancel), _) => {}
            (_, Signal::Run) => {
                registry.early.remove(id);
            }
            (_, signal) => {
                registry
                    .early
                    .insert(id.to_string(), (signal, Instant::now()));
            }
        }
    }

    /// The early request waiting for `id`, if any.
    #[cfg(test)]
    fn early(&self, id: &str) -> Option<Signal> {
        let mut registry = self.lock();
        registry.forget_stale();
        registry.early.get(id).map(|(signal, _)| *signal)
    }

    fn lock(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Registry {
    fn forget_stale(&mut self) {
        let keep = self.early_keep;
        self.early.retain(|_, (_, at)| at.elapsed() < keep);
    }
}

/// A running job's place in the registry. The job stops being running when
/// the last clone of the [`JobCtx`] holding it drops.
pub struct Attachment {
    jobs: Jobs,
    id: String,
    control: Arc<Control>,
}

impl Attachment {
    pub fn control(&self) -> &Arc<Control> {
        &self.control
    }
}

impl Drop for Attachment {
    fn drop(&mut self) {
        self.jobs.detach(&self.id);
    }
}

/// Where each item of a job sits in its journal, found by where it goes
/// from and to: a retry or a sync runs some of the items, in its own order.
#[derive(Debug, Default)]
pub struct Positions(HashMap<(String, Option<String>), u32>);

impl Positions {
    /// The positions of items given as `(position, from, to)`.
    pub fn new(items: impl IntoIterator<Item = (u32, String, Option<String>)>) -> Self {
        Self(
            items
                .into_iter()
                .map(|(position, from, to)| ((from, to), position))
                .collect(),
        )
    }

    /// The position of the item from `from` to `to`; `to` is `None` for
    /// an item with no destination, such as a delete's.
    pub fn of(&self, from: &str, to: Option<&str>) -> Option<u32> {
        self.0
            .get(&(from.to_string(), to.map(str::to_string)))
            .copied()
    }
}

/// Where a queued job reports its progress: the queue, which sends it on to
/// the UI with the job's state, and keeps in the journal what Resume needs.
pub(crate) trait Sink: Send + Sync {
    /// The job's meter moved.
    fn progressed(&self, id: &str);
    /// The job started counting, or started its work.
    fn phase(&self, id: &str, phase: Phase);
    /// One of the job's items ended.
    fn item(&self, id: &str, ended: Ended<'_>);
    /// The stage of the item at `position`, inode `stage_ino`, is about to
    /// go in place, copied from a source that was `snapshot` (as
    /// [`Snapshot::stored`] gives it). Returns once that's written, saying
    /// whether it was.
    fn placing(&self, id: &str, position: u32, stage_ino: u64, snapshot: String) -> bool;
    /// A batch rename is about to take the step `cursor` describes. Returns
    /// once that's written, saying whether it was.
    fn cursor(&self, id: &str, cursor: String) -> bool;
}

/// How one item of a job ended, at its position in the journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ended<'a> {
    pub position: u32,
    pub phase: ItemPhase,
    pub error: Option<String>,
    pub from: &'a str,
    pub to: Option<&'a str>,
}

/// What a job runs with: the app to report progress to, its control, and
/// its id. Without an id the job can't be paused or cancelled and reports
/// nothing; without an app or a queue it reports nothing. A job not run by
/// the queue counts as running until the last clone drops.
#[derive(Clone)]
pub struct JobCtx {
    app: Option<AppHandle>,
    id: Option<String>,
    control: Option<Arc<Control>>,
    /// Keeps a job not run by the queue registered while it runs.
    _attachment: Option<Arc<Attachment>>,
    meter: Arc<Meter>,
    sink: Option<Arc<dyn Sink>>,
    /// Where its items sit in the journal, for a job the queue runs.
    positions: Option<Arc<Positions>>,
    review: Option<crate::copier::MoveGuard>,
}

impl JobCtx {
    pub fn new(app: AppHandle, jobs: Jobs, id: Option<String>) -> Self {
        Self {
            app: Some(app),
            ..Self::detached(jobs, id)
        }
    }

    /// A job that reports to no app, for work run outside a command.
    pub fn detached(jobs: Jobs, id: Option<String>) -> Self {
        let attachment = id.as_deref().map(|id| Arc::new(jobs.attach(id)));

        Self {
            app: None,
            id,
            control: attachment
                .as_ref()
                .map(|attachment| attachment.control().clone()),
            _attachment: attachment,
            meter: Arc::default(),
            sink: None,
            positions: None,
            review: None,
        }
    }

    /// A job the queue runs, reporting to `sink`.
    pub(crate) fn queued(
        id: String,
        control: Arc<Control>,
        meter: Arc<Meter>,
        sink: Arc<dyn Sink>,
    ) -> Self {
        Self {
            app: None,
            id: Some(id),
            control: Some(control),
            _attachment: None,
            meter,
            sink: Some(sink),
            positions: None,
            review: None,
        }
    }

    /// The job, knowing where its items sit in the journal.
    pub(crate) fn with_positions(mut self, positions: Arc<Positions>) -> Self {
        self.positions = Some(positions);
        self
    }

    pub(crate) fn reviewed(&self, guard: crate::copier::MoveGuard) -> Self {
        Self {
            review: Some(guard),
            ..self.clone()
        }
    }

    pub(crate) fn recheck(&self) -> Result<()> {
        self.review.as_ref().map_or(Ok(()), |check| check(None))
    }

    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    /// Where the item from `from` to `to` sits in the job's journal.
    pub fn position_of(&self, from: &str, to: Option<&str>) -> Option<u32> {
        self.positions.as_ref()?.of(from, to)
    }

    /// The name of the stage of the item from `from` to `to`, beside `to`:
    /// the job's own, so it can be found after a quit or crash. `None` for
    /// work the queue doesn't run, whose stages get random names.
    pub fn stage_name(&self, from: &str, to: &str) -> Option<String> {
        self.stage_of(from, Some(to))
    }

    /// [`JobCtx::stage_name`] for the item `from` with no destination of its
    /// own, such as an archive a job unpacks.
    pub fn stage_of(&self, from: &str, to: Option<&str>) -> Option<String> {
        let position = self.position_of(from, to)?;
        Some(crate::copier::stage_name(self.id()?, position))
    }

    /// Records how `report`'s item ended, for a job the queue runs. An item
    /// a cancel stopped, or never reached, stays as it was.
    pub fn ended(&self, report: &ItemReport) {
        let (Some(sink), Some(id)) = (&self.sink, &self.id) else {
            return;
        };
        let Some(position) = self.position_of(&report.from, report.to.as_deref()) else {
            return;
        };
        let phase = match report.status {
            ItemStatus::Completed => ItemPhase::Done,
            ItemStatus::Failed | ItemStatus::Partial => ItemPhase::Failed,
            ItemStatus::Cancelled | ItemStatus::NotStarted => return,
        };
        sink.item(
            id,
            Ended {
                position,
                phase,
                error: report.errors.first().map(|error| error.message.clone()),
                from: &report.from,
                to: report.to.as_deref(),
            },
        );
    }

    /// What the copier tells just before the stage of the item from `from`
    /// to `to` goes in place: it records the stage's inode and what the
    /// source was, and waits for the record to be written, so Resume can
    /// tell the item there is this job's. `None` for work the queue doesn't
    /// run.
    pub fn placing_for(&self, from: &str, to: &str) -> Option<Placing> {
        let mut placing = self.journal_placing(from, to);
        if let Some(check) = &self.review {
            placing.get_or_insert_with(|| Placing::new(|_| {})).guard = Some(check.clone());
        }
        placing
    }

    fn journal_placing(&self, from: &str, to: &str) -> Option<Placing> {
        let position = self.position_of(from, Some(to))?;
        let sink = self.sink.clone()?;
        let id = self.id.clone()?;
        let from = from.to_string();
        Some(Placing::new(move |stage| {
            let Ok(metadata) = std::fs::symlink_metadata(stage) else {
                return;
            };
            let snapshot = Snapshot::take(&from)
                .map(|snapshot| snapshot.stored())
                .unwrap_or_default();
            sink.placing(&id, position, metadata.ino(), snapshot);
        }))
    }

    /// Records the step a batch rename is about to take, and waits for the
    /// record to be written.
    pub async fn record_cursor(&self, cursor: String) {
        let (Some(sink), Some(id)) = (self.sink.clone(), self.id.clone()) else {
            return;
        };
        let _ = tauri::async_runtime::spawn_blocking(move || sink.cursor(&id, cursor)).await;
    }

    /// The name of the stage of the one thing the job makes, such as an
    /// archive it packs, beside where it goes.
    pub fn output_stage(&self) -> Option<String> {
        Some(crate::copier::output_stage(self.id()?))
    }

    /// The start of [`JobCtx::output_stage`], for the sudo helper's own.
    pub fn output_prefix(&self) -> Option<String> {
        Some(crate::copier::output_prefix(self.id()?))
    }

    /// The start of every stage name of the item from `from` to `to`, as
    /// the sudo helper makes them, with a random end.
    pub fn stage_prefix(&self, from: &str, to: &str) -> Option<String> {
        let position = self.position_of(from, Some(to))?;
        Some(crate::copier::stage_prefix(self.id()?, position))
    }

    pub fn app(&self) -> Option<&AppHandle> {
        self.app.as_ref()
    }

    /// The job's control, when it has an id.
    pub fn control(&self) -> Option<&Arc<Control>> {
        self.control.as_ref()
    }

    /// See [`Control::checkpoint`]. A job without an id never stops.
    pub fn checkpoint(&self, path: Option<&Path>) -> Result<()> {
        self.control()
            .map_or(Ok(()), |control| control.checkpoint(path))
    }

    /// See [`Control::wait`]. A job without an id never stops.
    pub async fn wait(&self, path: Option<&Path>) -> Result<()> {
        match self.control() {
            Some(control) => control.wait(path).await,
            None => Ok(()),
        }
    }

    /// See [`Control::check`]. A job without an id never stops.
    pub fn check(&self, path: Option<&Path>) -> Result<()> {
        self.control().map_or(Ok(()), |control| control.check(path))
    }

    /// Runs `work`, but gives up with a cancel error as soon as the job is
    /// cancelled, rather than waiting for `work` to come back. A job without
    /// an id never stops.
    pub async fn unless_cancelled<T>(
        &self,
        at: Option<&Path>,
        work: impl std::future::Future<Output = Result<T>>,
    ) -> Result<T> {
        let Some(control) = self.control() else {
            return work.await;
        };
        tokio::select! {
            done = work => done,
            () = control.cancelled() => Err(control::cancelled(at)),
        }
    }

    /// Whether the job was cancelled, without waiting out a pause: for async
    /// code that must not block a runtime worker.
    pub fn cancelling(&self) -> bool {
        self.control().is_some_and(|control| control.is_cancelled())
    }

    /// Like [`JobCtx::checkpoint`], as a bool: waits out a pause, then says
    /// whether the job should stop.
    pub fn should_stop(&self) -> bool {
        self.checkpoint(None).is_err()
    }

    /// The job's progress, which its workers add to.
    pub fn meter(&self) -> &Arc<Meter> {
        &self.meter
    }

    /// Reports `progress`: the running counts of the job's main worker,
    /// added to the job's meter.
    pub fn progress(&self, progress: Progress) {
        self.meter.feed(MAIN_SLOT, &progress);
        self.report();
    }

    /// Reports the job's progress so far to the queue, at most once every
    /// [`REPORT_EVERY`].
    pub fn report(&self) {
        if self.meter.due(REPORT_EVERY) {
            self.report_now();
        }
    }

    fn report_now(&self) {
        if let (Some(sink), Some(id)) = (&self.sink, &self.id) {
            sink.progressed(id);
        }
    }

    /// Reports that the job's work started.
    pub fn started(&self) {
        self.report_now();
    }

    /// Reports that the job is counting what it will do, or doing it.
    pub fn phase(&self, phase: Phase) {
        if let (Some(sink), Some(id)) = (&self.sink, &self.id) {
            sink.phase(id, phase);
        }
    }
}

/// What a transfer run outside the copier, such as a remote one, stops for
/// and counts its bytes to: the control and progress of the job it runs
/// for, or nothing.
#[derive(Clone, Default)]
pub struct TransferControl {
    job: Option<JobCtx>,
    /// The name of the item's stage, beside where it goes, for a job's item.
    stage: Option<String>,
}

impl TransferControl {
    /// The control and progress of `job`.
    pub fn of(job: &JobCtx) -> Self {
        Self {
            job: Some(job.clone()),
            stage: None,
        }
    }

    /// This control, for an item written through the stage `name`, the
    /// job's own; `None` keeps a random name.
    pub fn staged(mut self, name: Option<String>) -> Self {
        self.stage = name;
        self
    }

    /// The name of the item's stage, when the job gave one.
    pub fn stage(&self) -> Option<&str> {
        self.stage.as_deref()
    }

    /// Whether the job is asked to pause.
    pub fn is_pausing(&self) -> bool {
        self.control()
            .is_some_and(|control| control.signal() == Signal::Pause)
    }

    /// Waits out a pause, then fails at `at` if the job was cancelled.
    pub async fn wait(&self, at: &str) -> Result<()> {
        match &self.job {
            Some(job) => job.wait(Some(Path::new(at))).await,
            None => Ok(()),
        }
    }

    /// Runs `work`, but gives up at `at` as soon as the job is cancelled. See
    /// [`JobCtx::unless_cancelled`].
    pub async fn unless_cancelled<T>(
        &self,
        at: &str,
        work: impl std::future::Future<Output = Result<T>>,
    ) -> Result<T> {
        match &self.job {
            Some(job) => job.unless_cancelled(Some(Path::new(at)), work).await,
            None => work.await,
        }
    }

    /// Adds `bytes` done to the job's progress.
    pub fn bytes(&self, bytes: u64) {
        if let Some(job) = &self.job {
            job.meter.add(bytes, 0);
            job.report();
        }
    }

    /// Takes back `bytes` counted for a file that starts again.
    pub fn take_back(&self, bytes: u64) {
        if let Some(job) = &self.job {
            job.meter.take_back(bytes);
        }
    }

    /// Adds one entry done to the job's progress.
    pub fn entry(&self) {
        if let Some(job) = &self.job {
            job.meter.add(0, 1);
            job.report();
        }
    }

    /// Names the file being moved, with how far into it the move is.
    pub fn current(&self, at: &str, bytes: u64, total_bytes: u64) {
        if let Some(job) = &self.job {
            job.meter.current(Some(at.to_string()), bytes, total_bytes);
        }
    }

    fn control(&self) -> Option<&Arc<Control>> {
        self.job.as_ref().and_then(JobCtx::control)
    }
}

/// Runs `task` on the blocking thread pool. If the task can't finish, the
/// error is [`ErrorKind::TaskJoin`] worded "File task failed: …".
pub async fn blocking<T, F>(task: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    blocking_as("File task failed", None, task).await
}

/// [`blocking`], with the join error worded "{failure}: …" and naming `path`.
pub async fn blocking_as<T, F>(failure: &str, path: Option<String>, task: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| {
            Error::new(ErrorKind::TaskJoin, format!("{failure}: {error}")).with_path(path)
        })?
}

#[cfg(test)]
mod tests;
