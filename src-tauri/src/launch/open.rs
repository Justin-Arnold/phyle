//! Opening an item in its default app, a chosen app or the editor, wherever
//! it lives: an archive entry is extracted first and a remote file
//! downloaded first, then kept in sync with its remote while it is open.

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

/// The apps that can open `path`, and which one is its default. A remote
/// file isn't downloaded for this.
pub async fn choices(store: &Db, path: String) -> Result<AppChoices> {
    let item = Item::new(path)?;
    let copy = item.local_copy().await?;
    let (file_type, remembered) = item.remembered(store, copy.as_deref())?;

    Ok(match copy {
        Some(path) => AppChoices::for_file(&path, remembered),
        None => AppChoices::for_type(file_type, remembered),
    })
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

/// Opens `path` with the app `app_id`, and remembers it as the default for
/// the file's type when `remember`, or forgets the default when not.
pub async fn with_app(
    app: AppHandle,
    store: &Db,
    remotes: &Remotes,
    edit_sync: &EditSync,
    path: String,
    app_id: String,
    remember: bool,
) -> Result<()> {
    let item = Item::new(path)?;
    let copy = item.fetch(remotes).await?;
    let (file_type, remembered) = item.remembered(store, Some(&copy.path))?;
    let choices = if copy.remote.is_some() {
        AppChoices::for_type(file_type.clone(), remembered)
    } else {
        AppChoices::for_file(&copy.path, remembered)
    };
    let Some(chosen) = choices.apps.iter().find(|choice| choice.id == app_id) else {
        return Err(Error::new(
            ErrorKind::Launch,
            "The selected app is no longer available.",
        )
        .at(item.path));
    };

    apps::open_in_app(&copy.path, &app_id)?;

    if remember {
        store.set_default_app(&file_type.key, &app_id, &chosen.name)?;
    } else {
        store.clear_default_app(&file_type.key)?;
    }

    copy.keep_synced(&app, edit_sync);
    Ok(())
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

    /// The item as a local file, without going to a remote: an archive
    /// entry extracted, a local file as it is. `None` for a remote file.
    async fn local_copy(&self) -> Result<Option<PathBuf>> {
        match &self.location {
            Location::Archive(archive) => extract(archive).await.map(Some),
            Location::Local(path) => Ok(Some(path.clone())),
            Location::Remote(_) => Ok(None),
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
