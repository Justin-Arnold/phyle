//! Session-scoped disk scans. Only the experimental build may start them.
use crate::error::{Error, ErrorKind, Result};
use crate::{
    disk::{self, DiskPage, DiskRow, Scans},
    jobs, paths,
};
use tauri::State;

#[tauri::command]
#[specta::specta]
pub async fn disk_choose(app: tauri::AppHandle, destination: bool) -> Result<Option<String>> {
    super::library::choose_folder(
        app,
        if destination {
            "Move to folder"
        } else {
            "Choose a folder to scan"
        },
    )
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_scan(id: String, path: String, scans: State<'_, Scans>) -> Result<DiskRow> {
    if !crate::identity::DISK {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Disk Explorer is unavailable in this build.",
        ));
    }
    let progress = scans.begin(id.clone());
    let tree = jobs::blocking(move || disk::scan(&paths::expand(&path)?, &progress)).await?;
    let root = scans.finish(&id, tree)?;
    if !root.folder {
        return Err(Error::new(
            ErrorKind::NotAFolder,
            "Choose a folder to scan.",
        ));
    }
    Ok(root)
}

#[tauri::command]
#[specta::specta]
pub fn disk_progress(id: String, stop: bool, scans: State<'_, Scans>) -> Result<u64> {
    Ok(scans.progress(&id, stop))
}

#[tauri::command]
#[specta::specta]
pub async fn disk_page(
    id: String,
    folder: u32,
    rank: bool,
    logical: bool,
    hidden: bool,
    offset: usize,
    scans: State<'_, Scans>,
) -> Result<DiskPage> {
    let tree = scans.tree(&id)?;
    jobs::blocking(move || tree.page(folder, rank, logical, hidden, offset)).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_inspect(path: String) -> Result<DiskRow> {
    if !crate::identity::DISK {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Disk Explorer is unavailable in this build.",
        ));
    }
    jobs::blocking(move || disk::inspect(&paths::expand(&path)?)).await
}
