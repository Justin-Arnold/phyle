//! Commands for drives.

use tauri::State;

use crate::drives::{self, Ejected};
use crate::error::Result;
use crate::model::Drive;
use crate::remote::Remotes;

#[tauri::command]
#[specta::specta]
pub async fn drives_list(remotes: State<'_, Remotes>) -> Result<Vec<Drive>> {
    drives::list(&remotes).await
}

#[tauri::command]
#[specta::specta]
pub async fn drive_mount(device_path: String) -> Result<Drive> {
    drives::mount(device_path).await
}

#[tauri::command]
#[specta::specta]
pub async fn drive_unlock(device_path: String, password: String) -> Result<Drive> {
    drives::unlock(device_path, password).await
}

#[tauri::command]
#[specta::specta]
pub async fn drive_eject(device_path: String) -> Result<Ejected> {
    drives::eject(device_path).await
}
