//! Commands that open items outside Phyle.

use tauri::{AppHandle, State};

use crate::db::Db;
use crate::error::Result;
use crate::launch::capture::{Captures, OutputPage, ToolRun};
use crate::launch::{icons, open, terminal, tools, AppChoices, EditSync};
use crate::remote::Remotes;

#[tauri::command]
#[specta::specta]
pub async fn launch_default(
    app: AppHandle,
    path: String,
    store: State<'_, Db>,
    remotes: State<'_, Remotes>,
    edit_sync: State<'_, EditSync>,
) -> Result<()> {
    open::by_default(app, &store, &remotes, &edit_sync, path).await
}

#[tauri::command]
#[specta::specta]
pub async fn launch_choices(paths: Vec<String>, store: State<'_, Db>) -> Result<AppChoices> {
    open::choices(&store, paths).await
}

#[tauri::command]
#[specta::specta]
pub async fn launch_icon(app: AppHandle, app_id: String) -> Result<Option<String>> {
    Ok(icons::for_app(app, app_id).await)
}

#[tauri::command]
#[specta::specta]
pub async fn launch_reset_default(key: String, store: State<'_, Db>) -> Result<()> {
    store.clear_default_app(&key)
}

#[tauri::command]
#[specta::specta]
pub async fn launch_with(
    app: AppHandle,
    request: open::LaunchRequest,
    store: State<'_, Db>,
    remotes: State<'_, Remotes>,
    edit_sync: State<'_, EditSync>,
) -> Result<Option<open::LaunchConfirmation>> {
    open::with_app(app, &store, &remotes, &edit_sync, request).await
}

#[tauri::command]
#[specta::specta]
pub async fn launch_editor(
    app: AppHandle,
    path: String,
    editor_command: Option<String>,
    store: State<'_, Db>,
    remotes: State<'_, Remotes>,
    edit_sync: State<'_, EditSync>,
) -> Result<()> {
    open::in_editor(app, &store, &remotes, &edit_sync, path, editor_command).await
}

#[tauri::command]
#[specta::specta]
pub async fn launch_tool(
    app: AppHandle,
    request: tools::ToolRequest,
    remotes: State<'_, Remotes>,
    edit_sync: State<'_, EditSync>,
) -> Result<Option<String>> {
    tools::run(app, &remotes, &edit_sync, request).await
}

#[tauri::command]
#[specta::specta]
pub async fn launch_reveal(path: String) -> Result<()> {
    open::reveal(path).await
}

#[tauri::command]
#[specta::specta]
pub fn launch_terminal(dir: String, command: Option<String>) -> Result<()> {
    terminal::open(dir, command)
}

#[tauri::command]
#[specta::specta]
pub fn tool_runs(runs: State<'_, Captures>) -> Vec<ToolRun> {
    runs.list()
}

#[tauri::command]
#[specta::specta]
pub async fn tool_output(
    id: String,
    until: Option<usize>,
    runs: State<'_, Captures>,
) -> Result<Option<OutputPage>> {
    let runs = runs.inner().clone();
    crate::jobs::blocking(move || Ok(runs.page(&id, until))).await
}

#[tauri::command]
#[specta::specta]
pub fn tool_stop(id: String, runs: State<'_, Captures>) {
    runs.stop(&id);
}

#[tauri::command]
#[specta::specta]
pub async fn tool_limits(
    per_run: u32,
    session: u32,
    disk: u32,
    runs: State<'_, Captures>,
) -> Result<()> {
    let runs = runs.inner().clone();
    crate::jobs::blocking(move || {
        runs.limits(per_run, session, disk);
        Ok(())
    })
    .await
}
