//! Commands that open items outside Phyle.

use tauri::{AppHandle, State};

use crate::db::Db;
use crate::error::Result;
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
pub async fn launch_choices(path: String, store: State<'_, Db>) -> Result<AppChoices> {
    open::choices(&store, path).await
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
    path: String,
    app_id: String,
    remember: bool,
    store: State<'_, Db>,
    remotes: State<'_, Remotes>,
    edit_sync: State<'_, EditSync>,
) -> Result<()> {
    open::with_app(app, &store, &remotes, &edit_sync, path, app_id, remember).await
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
    command: String,
    paths: Vec<String>,
    cwd: Option<String>,
    remotes: State<'_, Remotes>,
    edit_sync: State<'_, EditSync>,
) -> Result<()> {
    tools::run(app, &remotes, &edit_sync, command, paths, cwd).await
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
