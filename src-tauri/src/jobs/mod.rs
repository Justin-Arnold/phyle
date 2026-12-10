//! Long-running jobs: the registry the UI cancels, pauses and resumes them
//! through, the context a job runs with, its progress events, and the helper
//! that moves blocking work off the async runtime.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use tauri::AppHandle;

use crate::error::{Error, ErrorKind, Result};
use crate::model::Progress;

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

/// Where a queued job reports its progress: the queue, which sends it on to
/// the UI with the job's state.
pub(crate) trait Sink: Send + Sync {
    /// The job's meter moved.
    fn progressed(&self, id: &str);
    /// The job started counting, or started its work.
    fn phase(&self, id: &str, phase: Phase);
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
        }
    }

    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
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
}

impl TransferControl {
    /// The control and progress of `job`.
    pub fn of(job: &JobCtx) -> Self {
        Self {
            job: Some(job.clone()),
        }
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
