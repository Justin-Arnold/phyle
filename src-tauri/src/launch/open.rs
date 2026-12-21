//! Opening an item in its default app, a chosen app or the editor, wherever
//! it lives: an archive entry is extracted first and a remote file
//! downloaded first, then kept in sync with its remote while it is open.

mod selection;
#[cfg(test)]
mod tests;

use selection::Selection;
pub use selection::{LaunchConfirmation, LaunchRequest};

use std::path::{Path, PathBuf};

use tauri::AppHandle;

use crate::archive::ArchiveRef;
use crate::db::{Db, DefaultApp};
use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::location::Location;
use crate::provider::{self, Role};
use crate::remote::{RemoteRef, Remotes};

use super::apps::{self, AppChoices};
use super::desktop_entry::DesktopEntry;
use super::edit_sync::{EditSync, Target};
use super::file_types::FileType;
use super::tools;

/// Opens `path` in its default app: the one remembered for its type, or the
/// desktop's.
pub async fn by_default(
    app: AppHandle,
    store: &Db,
    remotes: &Remotes,
    edit_sync: &EditSync,
    path: String,
) -> Result<()> {
    let item = Item::new(path)?;
    // A remote file with nothing to open it isn't downloaded for nothing.
    if let Location::Remote(remote) = &item.location {
        let (_, remembered) = item.remembered(store, None)?;
        if remembered.is_none() && !apps::has_default_for_name(&remote.inner) {
            return Err(apps::no_default_app(&item.path));
        }
    }
    let copy = item.fetch(remotes).await?;
    let (_, remembered) = item.remembered(store, Some(&copy.path))?;

    apps::open_in_default(&copy.path, remembered)?;
    copy.keep_synced(&app, edit_sync);
    Ok(())
}

/// Inspect the whole selection once, without staging any remote files.
pub async fn choices(store: &Db, paths: Vec<String>) -> Result<AppChoices> {
    let store = store.clone();
    jobs::blocking(move || {
        let format = Selection::read(paths)?.format;
        let remembered = store.default_app(&format.key)?;
        Ok(AppChoices::for_type(format, remembered))
    })
    .await
}

/// Opens `path` with `editor_command`, or with its default app when no
/// command is set.
pub async fn in_editor(
    app: AppHandle,
    store: &Db,
    remotes: &Remotes,
    edit_sync: &EditSync,
    path: String,
    editor_command: Option<String>,
) -> Result<()> {
    let editor = tools::editor_command(editor_command);
    let item = Item::new(path)?;
    let copy = item.fetch(remotes).await?;
    let remembered = match editor {
        Some(_) => None,
        None => item.remembered(store, Some(&copy.path))?.1,
    };

    match &editor {
        Some(command) => tools::run_editor(command, &copy.path)?,
        None => apps::open_in_default(&copy.path, remembered)?,
    }

    copy.keep_synced(&app, edit_sync);
    Ok(())
}

/// Re-read the application and selection on confirmation. Do not fetch
/// remote files, extract members or save a preference until approved.
pub async fn with_app(
    app: AppHandle,
    store: &Db,
    remotes: &Remotes,
    edit_sync: &EditSync,
    request: LaunchRequest,
) -> Result<Option<LaunchConfirmation>> {
    let LaunchRequest {
        paths,
        app_id,
        remember,
        confirmed,
    } = request;
    let db = store.clone();
    let (selection, entry) = jobs::blocking(move || {
        let selection = Selection::read(paths)?;
        let unavailable = || {
            Error::new(
                ErrorKind::Launch,
                "The selected app is no longer available.",
            )
        };
        let entry = DesktopEntry::by_id(&app_id).ok_or_else(unavailable)?;
        if entry.unlisted {
            let default = db.default_app(&selection.format.key)?;
            let choices = AppChoices::for_type(selection.format.clone(), default);
            if !choices.apps.iter().any(|app| app.id == entry.id) {
                return Err(unavailable());
            }
        }
        Ok((selection, entry))
    })
    .await?;
    if let Some(prompt) =
        selection::needs_confirmation(&entry, selection.items.len(), confirmed.as_ref())
    {
        return Ok(Some(prompt));
    }

    let mut copies = Vec::with_capacity(selection.items.len());
    for item in &selection.items {
        copies.push(item.fetch(remotes).await?);
    }
    selection.verify_copies(&copies)?;
    selection::dispatch(
        copies,
        entry.accepts_many(),
        |paths| apps::launch(&entry, paths),
        |copy| copy.keep_synced(&app, edit_sync),
    )?;

    if remember && !selection.format.key.is_empty() {
        store.set_default_app(&selection.format.key, &entry.id, &entry.name)?;
    }
    Ok(None)
}

/// Shows `path` in the desktop's file manager; for an archive entry, the
/// archive file.
pub async fn reveal(path: String) -> Result<()> {
    let path = ArchiveRef::parse(&path)
        .map(|archive| archive.file().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(path));

    tauri_plugin_opener::reveal_item_in_dir(&path).map_err(|error| {
        Error::new(
            ErrorKind::Launch,
            format!("Unable to reveal item in the file manager: {error}"),
        )
        .at(path.to_string_lossy())
    })
}

/// An item to open, by the path the UI gave.
struct Item {
    path: String,
    location: Location,
}

impl Item {
    /// The item at `path`; a `remote://` path that names no remote is
    /// refused rather than taken for a local file.
    fn new(path: String) -> Result<Self> {
        let location = Location::read(&path)?;
        Ok(Self { path, location })
    }

    /// The item's type, and the app remembered for it. A remote file is
    /// typed by its name; anything else by its local `copy`, which for an
    /// archive entry is the entry extracted.
    fn remembered(
        &self,
        store: &Db,
        copy: Option<&Path>,
    ) -> Result<(FileType, Option<DefaultApp>)> {
        let file_type = match (&self.location, copy) {
            (Location::Remote(remote), _) => FileType::of_name(&remote.inner),
            (_, Some(copy)) => FileType::of_file(copy),
            (_, None) => FileType::of_file(Path::new(&self.path)),
        };
        let remembered = store.default_app(&file_type.key)?;
        Ok((file_type, remembered))
    }

    /// Looking at app choices must never materialise a remote or archive member.
    fn selection_type(&self) -> FileType {
        match &self.location {
            Location::Archive(archive) => FileType::of_name(archive.inner()),
            Location::Local(path) => FileType::of_file(path),
            Location::Remote(remote) => FileType::of_name(&remote.inner),
        }
    }

    /// The item as a local file: an archive entry extracted, a remote file
    /// downloaded, a local file as it is.
    async fn fetch(&self, remotes: &Remotes) -> Result<LocalCopy> {
        let (path, remote) = match &self.location {
            Location::Archive(archive) => (extract(archive).await?, None),
            Location::Local(path) => (path.clone(), None),
            Location::Remote(remote) => (
                provider::open_remote(remotes, remote.clone(), Role::Transfer)
                    .await?
                    .materialize()
                    .await?,
                Some(remote.clone()),
            ),
        };

        Ok(LocalCopy { path, remote })
    }
}

/// Extracts an archive entry to a temporary file.
async fn extract(archive: &ArchiveRef) -> Result<PathBuf> {
    let archive = archive.clone();
    jobs::blocking(move || archive.materialize()).await
}

/// A local file to open, and the remote file it was downloaded from.
struct LocalCopy {
    path: PathBuf,
    remote: Option<RemoteRef>,
}

impl LocalCopy {
    /// Uploads a downloaded copy back to its remote whenever it is saved.
    fn keep_synced(self, app: &AppHandle, edit_sync: &EditSync) {
        if let Some(remote) = self.remote {
            edit_sync.watch(
                app,
                vec![Target {
                    copy: self.path,
                    remote,
                }],
            );
        }
    }
}
