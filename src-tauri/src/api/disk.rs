//! Session-scoped disk scans. Only the experimental build may start them.
use crate::db::ItemPhase;
use crate::disk::cleanup::{self, CheckedPath, Cleanup, CleanupAction};
use crate::disk::duplicates::{self, Comparisons, DuplicateReport};
use crate::error::{Error, ErrorKind, Result};
use crate::jobs::Queue;
use crate::{
    disk::{self, DiskPage, DiskRow, Scans},
    jobs, paths,
};
use tauri::State;

#[tauri::command]
#[specta::specta]
pub async fn disk_media(
    id: String,
    folder: u32,
    mode: String,
    partial: bool,
    loose: bool,
    scans: State<'_, Scans>,
    search: State<'_, disk::media::MediaSearch>,
) -> Result<disk::media::MediaMatches> {
    let tree = scans.tree(&id)?;
    let progress = search.0.begin(id);
    jobs::blocking(move || tree.media(folder, &mode, partial, loose, &progress)).await
}

#[tauri::command]
#[specta::specta]
pub fn disk_media_progress(
    id: String,
    stop: bool,
    search: State<'_, disk::media::MediaSearch>,
) -> Result<u64> {
    Ok(search.0.progress(&id, stop))
}

#[tauri::command]
#[specta::specta]
pub async fn disk_tracking(action: String) -> Result<disk::activity::Tracking> {
    jobs::blocking(move || disk::activity::control(&action)).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_apps() -> Result<disk::applications::AppInventory> {
    jobs::blocking(disk::applications::inventory).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_uninstall(stamp: String) -> Result<Vec<String>> {
    jobs::blocking(move || disk::applications::uninstall(stamp)).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_flatpak(stamp: String, languages: Option<String>) -> Result<()> {
    jobs::blocking(move || disk::applications::configure(stamp, languages)).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_nix_roots() -> Result<disk::nix::NixInfo> {
    jobs::blocking(disk::nix::inventory).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_nix_closure(path: String, stamp: String) -> Result<disk::nix::NixClosure> {
    jobs::blocking(move || disk::nix::closure(&path, &stamp)).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_nix_remove(path: String, stamp: String) -> Result<()> {
    jobs::blocking(move || disk::nix::remove_old(&path, &stamp)).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_nix_garbage(approved: Option<String>) -> Result<disk::nix::NixGarbage> {
    jobs::blocking(move || disk::nix::garbage(approved)).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_junk(
    id: String,
    folder: u32,
    offset: usize,
    scans: State<'_, Scans>,
) -> Result<disk::junk::JunkPage> {
    let tree = scans.tree(&id)?;
    jobs::blocking(move || tree.junk(folder, offset)).await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_compare(
    id: String,
    folders: Vec<String>,
    libraries: Vec<String>,
    comparisons: State<'_, Comparisons>,
) -> Result<DuplicateReport> {
    if !crate::identity::DISK {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Duplicate Finder requires Phyle Disk.",
        ));
    }
    let progress = comparisons.progress.begin(id.clone());
    *comparisons.report.lock().unwrap() = None;
    let report = jobs::blocking(move || duplicates::search(folders, libraries, &progress)).await?;
    *comparisons.report.lock().unwrap() = Some((id.clone(), report));
    comparisons.page(&id, 0)
}

#[tauri::command]
#[specta::specta]
pub fn disk_compare_progress(
    id: String,
    stop: bool,
    comparisons: State<'_, Comparisons>,
) -> Result<u64> {
    Ok(comparisons.progress.progress(&id, stop))
}

#[tauri::command]
#[specta::specta]
pub fn disk_matches(
    id: String,
    offset: usize,
    comparisons: State<'_, Comparisons>,
) -> Result<DuplicateReport> {
    comparisons.page(&id, offset)
}

#[tauri::command]
#[specta::specta]
pub async fn disk_destination(path: String) -> Result<CheckedPath> {
    jobs::blocking(move || cleanup::destination(&paths::expand(&path)?)).await
}

#[derive(serde::Serialize, specta::Type)]
pub struct CleanupReview {
    action: CleanupAction,
    destination: Option<String>,
    ready: Vec<String>,
    held: Vec<String>,
}

#[tauri::command]
#[specta::specta]
pub fn disk_protect(paths: Vec<String>) -> Result<()> {
    cleanup::protect(paths)
}

#[tauri::command]
#[specta::specta]
pub async fn disk_review(
    batch: Option<Cleanup>,
    job_id: Option<String>,
    queue: State<'_, Queue>,
) -> Result<CleanupReview> {
    let (batch, kept) = match (batch, job_id) {
        (Some(c), None) if crate::identity::DISK => (c, None),
        (None, Some(id)) if crate::identity::DISK => {
            let (c, k) = queue.cleanup_remaining(&id).ok_or_else(|| {
                Error::new(
                    ErrorKind::Missing,
                    "This cleanup job is no longer available.",
                )
            })?;
            (c, Some(k))
        }
        _ => {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Choose one cleanup batch.",
            ))
        }
    };
    jobs::blocking(move || {
        batch.validate()?;
        let mut result = CleanupReview {
            action: batch.action,
            destination: batch.destination.as_ref().map(|p| p.path.clone()),
            ready: vec![],
            held: vec![],
        };
        for (i, item) in batch.items.iter().enumerate() {
            if let Some(k) = &kept {
                match k.items.get(i).map(|it| it.phase) {
                    Some(ItemPhase::Done) => continue,
                    Some(ItemPhase::Pending) => (),
                    _ => {
                        result
                            .held
                            .push(format!("{} — Previous attempt needs review.", item.path));
                        continue;
                    }
                }
            }
            match batch.check(item) {
                Ok(()) => result.ready.push(item.path.clone()),
                Err(e) => result.held.push(format!("{} — {}", item.path, e.message)),
            }
        }
        Ok(result)
    })
    .await
}

#[tauri::command]
#[specta::specta]
pub async fn disk_resume(
    job_id: String,
    approved: Vec<String>,
    queue: State<'_, Queue>,
) -> Result<()> {
    if approved.is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "There are no reviewed items to continue.",
        ));
    }
    let (batch, _) = queue
        .cleanup_remaining(&job_id)
        .ok_or_else(|| Error::new(ErrorKind::Missing, "Cleanup is no longer available."))?;
    for item in &batch.items {
        if approved.contains(&item.path) {
            batch.check_protection(item)?;
        }
    }
    queue
        .resume_reviewed(&job_id, None, Some(approved.into_iter().collect()))
        .await?;
    Ok(())
}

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
    scans.finish(&id, tree)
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
