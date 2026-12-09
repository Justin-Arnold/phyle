//! Commands that cancel, pause and resume a running job.

use tauri::State;

use crate::error::{Error, ErrorKind, Result};
use crate::jobs::Jobs;

#[tauri::command]
#[specta::specta]
pub async fn job_cancel(job_id: String, jobs: State<'_, Jobs>) -> Result<()> {
    if job_id.trim().is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Unable to cancel an operation without a job id.",
        ));
    }

    jobs.cancel(&job_id);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn job_pause(job_id: String, jobs: State<'_, Jobs>) -> Result<()> {
    if job_id.trim().is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Unable to pause an operation without a job id.",
        ));
    }

    jobs.pause(&job_id);
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn job_resume(job_id: String, jobs: State<'_, Jobs>) -> Result<()> {
    if job_id.trim().is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Unable to resume an operation without a job id.",
        ));
    }

    jobs.resume(&job_id);
    Ok(())
}
