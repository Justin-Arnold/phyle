//! One item at a time, wherever it is: listing a folder, an item's details,
//! creating, chmod and rename, and whether items share a device.

use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::archive_side;
use crate::archive;
use crate::backend;
use crate::copier::Symlinks;
use crate::error::{Error, Result};
use crate::jobs;
use crate::location::Location;
use crate::model::EntryDetails;
use crate::paths;
use crate::provider::{self, Role};
use crate::remote::{RemoteRef, Remotes};

/// Whether every path in `paths` is on the same device as
/// `target_directory`: one disk, or one remote as its provider sees it, such
/// as one share of an SMB server. Archive entries never are.
pub async fn same_device(
    remotes: &Remotes,
    paths: Vec<String>,
    target_directory: String,
) -> Result<bool> {
    let Some(first) = paths.first() else {
        return Ok(true);
    };

    if Location::is_archive(&target_directory)
        || paths.iter().any(|path| Location::is_archive(path))
    {
        return Ok(false);
    }

    if let Some(target) = RemoteRef::parse(&target_directory) {
        let Some(items) = paths
            .iter()
            .map(|path| RemoteRef::parse(path).filter(|item| item.remote == target.remote))
            .collect::<Option<Vec<_>>>()
        else {
            return Ok(false);
        };
        let provider = remotes.provider(&target.remote, Role::Browse).await?;
        return Ok(items
            .iter()
            .all(|item| provider.same_device(&item.inner, &target.inner)));
    }

    if Location::is_remote(first) || paths.iter().any(|path| Location::is_remote(path)) {
        return Ok(false);
    }

    jobs::blocking_as("Volume comparison failed", None, move || {
        // Items land where the folder really is; a link among them moves as
        // itself.
        let target = device(&paths::expand(&target_directory)?, true)?;

        for path in &paths {
            if device(&paths::expand(path)?, false)? != target {
                return Ok(false);
            }
        }

        Ok(true)
    })
    .await
}

/// The device `path` is on: the one its target is on when `follow`ing a
/// symlink, else the link's own.
fn device(path: &Path, follow: bool) -> Result<u64> {
    let metadata = if follow {
        std::fs::metadata(path)
    } else {
        std::fs::symlink_metadata(path)
    };
    metadata
        .map(|metadata| metadata.dev())
        .map_err(|error| Error::io("Unable to read volume metadata", path, error))
}

pub async fn details(
    remotes: &Remotes,
    path: String,
    sudo_password: Option<String>,
) -> Result<EntryDetails> {
    provider::open(remotes, &path, sudo_password, Role::Browse)
        .await?
        .details()
        .await
}

/// Probe a suggested name without listing the whole folder. A broken
/// symlink occupies its name, too. The create itself still decides.
pub async fn entry_exists(remotes: &Remotes, path: String) -> Result<bool> {
    if matches!(Location::parse(&path), Location::Local(_)) {
        let path = paths::expand(&path)?;
        return backend::run(None, move |_| match path.symlink_metadata() {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(Error::io("Unable to check the name", &path, error)),
        })
        .await;
    }
    let at = provider::open(remotes, &path, None, Role::Browse).await?;
    Ok(at.provider().lookup(at.inner()).await?.is_some())
}

pub async fn create_folder(
    remotes: &Remotes,
    path: String,
    sudo_password: Option<String>,
) -> Result<()> {
    provider::open(remotes, &path, sudo_password, Role::Browse)
        .await?
        .create_folder()
        .await
}

pub async fn create_file(
    remotes: &Remotes,
    path: String,
    sudo_password: Option<String>,
) -> Result<()> {
    provider::open(remotes, &path, sudo_password, Role::Browse)
        .await?
        .create_file()
        .await
}

/// Sets the Unix mode of `path`, and of everything under it when
/// `recursive`.
pub async fn chmod(
    remotes: &Remotes,
    path: String,
    mode: u32,
    recursive: bool,
    sudo_password: Option<String>,
) -> Result<()> {
    let at = provider::open(remotes, &path, sudo_password.clone(), Role::Browse).await?;

    if at.remote().is_none() {
        return at.provider().chmod(at.inner(), mode, recursive).await;
    }

    // A local-folder remote has a real local path, changed locally, so
    // recursion and sudo work there too.
    if let Some(local) = at.provider().local_path(at.inner()) {
        let local = local.to_string_lossy().into_owned();
        let result = backend::run(sudo_password, move |fs| fs.chmod(&local, mode, recursive)).await;

        if result.is_ok() {
            // Drop cached metadata so the new permissions show on refresh.
            at.forget();
        }

        return result;
    }

    // Other remotes change permissions themselves if they can: SFTP one
    // item at a time, SMB not at all.
    at.provider().chmod(at.inner(), mode, recursive).await?;
    at.forget();
    Ok(())
}

/// Renames or moves one item. Between remotes, or between a remote and a
/// local folder, it is a move.
pub async fn rename(
    remotes: &Remotes,
    from: String,
    to: String,
    sudo_password: Option<String>,
) -> Result<()> {
    if let Some(inside) = archive_side(&from, &to) {
        return Err(archive::read_only(inside));
    }

    match (RemoteRef::parse(&from), RemoteRef::parse(&to)) {
        (Some(from), Some(to)) if from.remote == to.remote => remotes.rename(from, to).await,
        (Some(from), Some(to)) => remotes.relocate(from, to, false).await,
        (Some(from), None) => {
            remotes
                .move_download(from, &paths::expand(&to)?, false)
                .await
        }
        (None, Some(to)) => {
            remotes
                .move_upload(&paths::expand(&from)?, to, false, Symlinks::Preserve)
                .await
        }
        (None, None) => backend::run(sudo_password, move |fs| fs.rename(&from, &to)).await,
    }
}
