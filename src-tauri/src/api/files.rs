//! Commands for folders, entries and batches of items.

use tauri::{AppHandle, State};

use crate::db::Db;
use crate::error::Result;
use crate::jobs::{JobCtx, Jobs};
use crate::model::{BatchReport, Entry, EntryDetails};
use crate::paths;
use crate::remote::Remotes;
use crate::transfer::{self, BatchItem, Disposal};

#[tauri::command]
#[specta::specta]
pub async fn folder_list(
    path: String,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
    store: State<'_, Db>,
) -> Result<Vec<Entry>> {
    let mut entries = transfer::list(&remotes, path, sudo_password).await?;
    store.tag_entries(&mut entries);
    Ok(entries)
}

#[tauri::command]
#[specta::specta]
pub async fn folder_home() -> Result<String> {
    paths::home().map(|path| path.to_string_lossy().into_owned())
}

#[tauri::command]
#[specta::specta]
pub async fn folder_create(
    path: String,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    transfer::create_folder(&remotes, path, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn file_create(
    path: String,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    transfer::create_file(&remotes, path, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn entry_details(
    path: String,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<EntryDetails> {
    transfer::details(&remotes, path, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn entry_rename(
    from: String,
    to: String,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    transfer::rename(&remotes, from, to, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn entry_chmod(
    path: String,
    mode: u32,
    recursive: bool,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<()> {
    transfer::chmod(&remotes, path, mode, recursive, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn paths_same_device(paths: Vec<String>, target_directory: String) -> Result<bool> {
    transfer::same_device(paths, target_directory).await
}

#[tauri::command]
#[specta::specta]
pub async fn items_copy(
    app: AppHandle,
    jobs: State<'_, Jobs>,
    items: Vec<BatchItem>,
    job_id: Option<String>,
    sudo_password: Option<String>,
    max_concurrency: Option<u32>,
    remotes: State<'_, Remotes>,
) -> Result<BatchReport> {
    let job = JobCtx::new(app, jobs.inner().clone(), job_id);
    let _guard = job.guard();
    transfer::copy(&job, &remotes, items, sudo_password, max_concurrency).await
}

#[tauri::command]
#[specta::specta]
pub async fn items_move(
    app: AppHandle,
    jobs: State<'_, Jobs>,
    items: Vec<BatchItem>,
    job_id: Option<String>,
    sudo_password: Option<String>,
    max_concurrency: Option<u32>,
    remotes: State<'_, Remotes>,
) -> Result<BatchReport> {
    let job = JobCtx::new(app, jobs.inner().clone(), job_id);
    let _guard = job.guard();
    transfer::relocate(&job, &remotes, items, sudo_password, max_concurrency).await
}

#[tauri::command]
#[specta::specta]
pub async fn items_delete(
    paths: Vec<String>,
    delete_mode: Option<Disposal>,
    sudo_password: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<BatchReport> {
    transfer::delete(&remotes, paths, delete_mode, sudo_password).await
}

#[tauri::command]
#[specta::specta]
pub async fn items_restore(paths: Vec<String>) -> Result<()> {
    transfer::restore(paths).await
}
