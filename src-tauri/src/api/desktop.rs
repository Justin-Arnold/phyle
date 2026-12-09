//! Commands for the desktop around the file manager: folder comparison, git
//! status, folder watching, the system clipboard, sizes, the window-button
//! layout, and quitting.

use tauri::{AppHandle, State};

use crate::desktop::clipboard::{self, ClipboardFiles, ClipboardRequest};
use crate::desktop::compare::{self, Comparison, Options};
use crate::desktop::git::{self, GitStatus};
use crate::desktop::size::{self, Sizes};
use crate::desktop::{buttons, window, FolderWatch};
use crate::error::Result;
use crate::jobs::{JobCtx, Jobs};
use crate::remote::Remotes;

#[tauri::command]
#[specta::specta]
pub async fn folders_compare(
    left: String,
    right: String,
    options: Option<Options>,
) -> Result<Comparison> {
    compare::folders(left, right, options).await
}

#[tauri::command]
#[specta::specta]
pub async fn git_info(path: String) -> Result<Option<GitStatus>> {
    git::info(path).await
}

#[tauri::command]
#[specta::specta]
pub async fn watch_folders(
    app: AppHandle,
    paths: Vec<String>,
    watch: State<'_, FolderWatch>,
) -> Result<Vec<String>> {
    watch.set(app, paths).await
}

#[tauri::command]
#[specta::specta]
pub async fn clipboard_put_files(app: AppHandle, payload: ClipboardRequest) -> Result<bool> {
    clipboard::put_files(app, payload).await
}

#[tauri::command]
#[specta::specta]
pub async fn clipboard_get_files(app: AppHandle) -> Result<Option<ClipboardFiles>> {
    clipboard::get_files(app).await
}

#[tauri::command]
#[specta::specta]
pub async fn items_measure(
    app: AppHandle,
    jobs: State<'_, Jobs>,
    paths: Vec<String>,
    job_id: Option<String>,
    remotes: State<'_, Remotes>,
) -> Result<Sizes> {
    let job = JobCtx::new(app, jobs.inner().clone(), job_id);
    let _guard = job.guard();
    size::measure(&job, &remotes, paths).await
}

/// The desktop's window-button layout, such as `appmenu:close`.
// Synchronous, so Tauri runs it on the main thread, where GTK may be used.
#[tauri::command]
#[specta::specta]
pub fn button_layout() -> Option<String> {
    buttons::current()
}

#[tauri::command]
#[specta::specta]
pub fn app_quit(app: AppHandle) {
    window::save(&app);
    app.exit(0);
}
