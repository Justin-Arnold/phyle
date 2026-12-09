//! Commands that create and extract archives.

use tauri::{AppHandle, State};

use crate::archive::{task, PackOptions};
use crate::error::Result;
use crate::jobs::{JobCtx, Jobs};
use crate::remote::Remotes;

#[tauri::command]
#[specta::specta]
pub async fn archive_create(
    app: AppHandle,
    jobs: State<'_, Jobs>,
    paths: Vec<String>,
    destination: String,
    options: Option<PackOptions>,
    overwrite: bool,
    job_id: Option<String>,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    let job = JobCtx::new(app, jobs.inner().clone(), job_id);
    let _guard = job.guard();
    task::create(
        &job,
        &remotes,
        paths,
        destination,
        options,
        overwrite,
        sudo_password,
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn archive_extract(
    app: AppHandle,
    jobs: State<'_, Jobs>,
    paths: Vec<String>,
    destination_directory: String,
    job_id: Option<String>,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<Vec<String>> {
    let job = JobCtx::new(app, jobs.inner().clone(), job_id);
    let _guard = job.guard();
    task::extract(&job, &remotes, paths, destination_directory, sudo_password).await
}
