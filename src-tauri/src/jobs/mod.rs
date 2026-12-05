//! Long-running jobs: the registry the UI cancels, pauses and resumes them
//! through, the context a job runs with, its progress events, and the helper
//! that moves blocking work off the async runtime.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::error::{Error, ErrorKind, Result};
use crate::events;
use crate::model::Progress;

const PAUSE_POLL: Duration = Duration::from_millis(120);

/// Cancel and pause requests, by job id. A request may arrive before its job
/// starts; it stays in effect until the job's [`JobGuard`] drops.
#[derive(Clone, Default)]
pub struct Jobs {
    cancelled: Arc<Mutex<HashSet<String>>>,
    paused: Arc<Mutex<HashSet<String>>>,
}

impl Jobs {
    pub fn cancel(&self, id: &str) {
        if let Ok(mut cancelled) = self.cancelled.lock() {
            cancelled.insert(id.to_string());
        }
    }

    pub fn pause(&self, id: &str) {
        if let Ok(mut paused) = self.paused.lock() {
            paused.insert(id.to_string());
        }
    }

    /// Lifts a pause. A cancel stays in effect.
    pub fn resume(&self, id: &str) {
        if let Ok(mut paused) = self.paused.lock() {
            paused.remove(id);
        }
    }

    /// Forgets every request for `id`, so a later job with that id starts
    /// clean.
    pub fn finish(&self, id: &str) {
        if let Ok(mut cancelled) = self.cancelled.lock() {
            cancelled.remove(id);
        }
        self.resume(id);
    }

    /// Clears the job's requests when the returned guard drops.
    pub fn guard(&self, id: Option<String>) -> JobGuard {
        JobGuard {
            jobs: self.clone(),
            id,
        }
    }

    fn cancel_flagged(&self, id: Option<&str>) -> bool {
        let Some(id) = id else {
            return false;
        };

        self.cancelled
            .lock()
            .map(|cancelled| cancelled.contains(id))
            .unwrap_or(false)
    }

    fn pause_flagged(&self, id: Option<&str>) -> bool {
        let Some(id) = id else {
            return false;
        };

        self.paused
            .lock()
            .map(|paused| paused.contains(id))
            .unwrap_or(false)
    }

    /// Whether the job was cancelled, without waiting out a pause: for async
    /// code that must not block a runtime worker.
    pub fn cancelling(&self, id: Option<&str>) -> bool {
        self.cancel_flagged(id)
    }

    /// Blocks while the job is paused, then fails with
    /// [`ErrorKind::Cancelled`] at `path` if it was cancelled. A job without
    /// an id never stops.
    pub fn checkpoint(&self, id: Option<&str>, path: Option<&Path>) -> Result<()> {
        loop {
            if self.cancel_flagged(id) {
                return Err(
                    Error::new(ErrorKind::Cancelled, "The file operation was cancelled.")
                        .with_path(path.map(|path| path.to_string_lossy().into_owned())),
                );
            }

            if !self.pause_flagged(id) {
                return Ok(());
            }

            thread::sleep(PAUSE_POLL);
        }
    }

    /// Like [`Jobs::checkpoint`], as a bool: waits out a pause, then says
    /// whether the job should stop.
    pub fn should_stop(&self, id: Option<&str>) -> bool {
        self.checkpoint(id, None).is_err()
    }
}

/// Clears a job's cancel and pause requests when dropped.
pub struct JobGuard {
    jobs: Jobs,
    id: Option<String>,
}

impl Drop for JobGuard {
    fn drop(&mut self) {
        if let Some(id) = &self.id {
            self.jobs.finish(id);
        }
    }
}

/// The payload of [`events::JOB_PROGRESS`].
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobProgress {
    job_id: String,
    operation: String,
    status: String,
    #[serde(flatten)]
    progress: Progress,
}

/// What a job runs with: the app to report progress to, the registry to
/// check for cancel and pause, and the job's id. Without an id the job can't
/// be cancelled and reports nothing; without an app it reports nothing.
#[derive(Clone)]
pub struct JobCtx {
    app: Option<AppHandle>,
    jobs: Jobs,
    id: Option<String>,
}

impl JobCtx {
    pub fn new(app: AppHandle, jobs: Jobs, id: Option<String>) -> Self {
        Self {
            app: Some(app),
            jobs,
            id,
        }
    }

    /// A job that reports to no app, for work run outside a command.
    pub fn detached(jobs: Jobs, id: Option<String>) -> Self {
        Self {
            app: None,
            jobs,
            id,
        }
    }

    pub fn id(&self) -> Option<&str> {
        self.id.as_deref()
    }

    pub fn app(&self) -> Option<&AppHandle> {
        self.app.as_ref()
    }

    /// Clears this job's requests when the returned guard drops.
    pub fn guard(&self) -> JobGuard {
        self.jobs.guard(self.id.clone())
    }

    /// See [`Jobs::checkpoint`].
    pub fn checkpoint(&self, path: Option<&Path>) -> Result<()> {
        self.jobs.checkpoint(self.id(), path)
    }

    /// See [`Jobs::cancelling`].
    pub fn cancelling(&self) -> bool {
        self.jobs.cancelling(self.id())
    }

    /// See [`Jobs::should_stop`].
    pub fn should_stop(&self) -> bool {
        self.jobs.should_stop(self.id())
    }

    /// Reports `progress` of `operation` as running.
    pub fn progress(&self, operation: &str, progress: Progress) {
        let (Some(app), Some(id)) = (&self.app, &self.id) else {
            return;
        };

        let _ = app.emit(
            events::JOB_PROGRESS,
            JobProgress {
                job_id: id.clone(),
                operation: operation.to_string(),
                status: "running".to_string(),
                progress,
            },
        );
    }

    /// Reports that `operation` is running, with no counts yet.
    pub fn started(&self, operation: &str) {
        self.progress(operation, Progress::default());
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
