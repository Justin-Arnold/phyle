//! Commands for the desktop around the file manager: folder comparison, git
//! status, folder watching, the system clipboard, sizes, the window-button
//! layout, and quitting.

use tauri::{AppHandle, Manager, State};

use crate::desktop::clipboard::{self, ClipboardFiles, ClipboardRequest};
use crate::desktop::compare::{self, Comparison, Options};
use crate::desktop::git::{self, GitStatus};
use crate::desktop::window::MAIN_WINDOW;
use crate::desktop::{buttons, FolderWatch, QuitGate, Show, Shows};
use crate::error::Result;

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

/// The desktop's window-button layout, such as `appmenu:close`.
// Synchronous, so Tauri runs it on the main thread, where GTK may be used.
#[tauri::command]
#[specta::specta]
pub fn button_layout() -> Option<String> {
    buttons::current()
}

/// The folders other apps asked to show, each once.
#[tauri::command]
#[specta::specta]
pub fn shows_take(shows: State<'_, Shows>) -> Vec<Show> {
    shows.take()
}

/// Quits Phyle, once asked whether to with jobs running.
#[tauri::command]
#[specta::specta]
pub fn app_quit(app: AppHandle, gate: State<'_, QuitGate>) {
    gate.confirm();
    if let Some(window) = app.get_webview_window(MAIN_WINDOW) {
        let _ = window.close();
    }
}

/// Keeps Phyle open, once asked whether to quit with jobs running: the
/// next close asks again.
#[tauri::command]
#[specta::specta]
pub fn app_keep_running(gate: State<'_, QuitGate>) {
    gate.stay();
}
