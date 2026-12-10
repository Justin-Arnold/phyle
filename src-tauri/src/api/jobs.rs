//! Commands that start jobs and pause, resume, cancel and dismiss them.

use tauri::State;

use crate::error::{Error, ErrorKind, Result};
use crate::jobs::queue::{JobStart, JobState, JobStatus};
use crate::jobs::Queue;

/// Starts a job: running, or queued behind a job on one of its disks or
/// servers. A sudo password is kept in memory for this job only.
#[tauri::command]
#[specta::specta]
pub async fn job_start(
    start: JobStart,
    sudo_password: Option<String>,
    queue: State<'_, Queue>,
) -> Result<JobState> {
    queue.start(start, sudo_password).await
}

/// Every job, oldest first.
#[tauri::command]
#[specta::specta]
pub async fn job_list(queue: State<'_, Queue>) -> Result<Vec<JobState>> {
    Ok(queue.list())
}

#[tauri::command]
#[specta::specta]
pub async fn job_cancel(job_id: String, queue: State<'_, Queue>) -> Result<()> {
    queue.cancel(named(&job_id, "cancel")?);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn job_pause(job_id: String, queue: State<'_, Queue>) -> Result<()> {
    queue.pause(named(&job_id, "pause")?);
    Ok(())
}

/// Resumes a paused job, or carries on with one a quit or crash cut short;
/// one that ran as root needs the password again.
#[tauri::command]
#[specta::specta]
pub async fn job_resume(
    job_id: String,
    sudo_password: Option<String>,
    queue: State<'_, Queue>,
) -> Result<()> {
    let id = named(&job_id, "resume")?;
    if queue
        .state(id)
        .is_some_and(|state| state.status == JobStatus::Interrupted)
    {
        queue.resume_interrupted(id, sudo_password).await?;
    } else {
        queue.resume(id);
    }
    Ok(())
}

/// Starts a queued job without waiting its turn.
#[tauri::command]
#[specta::specta]
pub async fn job_start_now(job_id: String, queue: State<'_, Queue>) -> Result<()> {
    queue.start_now(named(&job_id, "start")?);
    Ok(())
}

/// Runs a failed job's items again in the same job: those it left
/// untouched or, with a sudo password, those denied access, as root.
#[tauri::command]
#[specta::specta]
pub async fn job_retry(
    job_id: String,
    sudo_password: Option<String>,
    queue: State<'_, Queue>,
) -> Result<JobState> {
    queue.retry(named(&job_id, "retry")?, sudo_password)
}

/// Forgets a finished job.
#[tauri::command]
#[specta::specta]
pub async fn job_dismiss(job_id: String, queue: State<'_, Queue>) -> Result<()> {
    queue.dismiss(named(&job_id, "dismiss")?);
    Ok(())
}

fn named<'a>(job_id: &'a str, verb: &str) -> Result<&'a str> {
    if job_id.trim().is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            format!("Unable to {verb} an operation without a job id."),
        ));
    }
    Ok(job_id)
}
