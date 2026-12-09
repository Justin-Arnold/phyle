//! One item at a time, wherever it is: listing a folder, an item's details,
//! creating, chmod and rename, and whether items share a device.

use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::archive_side;
use crate::archive;
use crate::backend;
use crate::copier::Symlinks;
use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::location::Location;
use crate::model::{Entry, EntryDetails};
use crate::paths;
use crate::provider::{self, Role};
use crate::remote::{RemoteRef, Remotes};

/// The entries of a local folder, a folder inside an archive, or a remote
/// folder.
pub async fn list(
    remotes: &Remotes,
    path: String,
    sudo_password: Option<String>,
) -> Result<Vec<Entry>> {
    provider::open(remotes, &path, sudo_password, Role::Browse)
        .await?
        .list()
        .await
}

/// Whether every path in `paths` is on the same device or remote as
/// `target_directory`. Archive entries never are.
pub async fn same_device(paths: Vec<String>, target_directory: String) -> Result<bool> {
    let Some(first) = paths.first() else {
        return Ok(true);
    };

    if Location::is_archive(&target_directory)
        || paths.iter().any(|path| Location::is_archive(path))
    {
        return Ok(false);
    }

    if let Some(target) = RemoteRef::parse(&target_directory) {
        return Ok(paths.iter().all(|path| {
            RemoteRef::parse(path).is_some_and(|remote| remote.remote == target.remote)
        }));
    }

    if Location::is_remote(first) || paths.iter().any(|path| Location::is_remote(path)) {
        return Ok(false);
    }

    jobs::blocking_as("Volume comparison failed", None, move || {
        let target = device(&paths::expand(&target_directory)?)?;

        for path in &paths {
            if device(&paths::expand(path)?)? != target {
                return Ok(false);
            }
        }

        Ok(true)
    })
    .await
}

/// The device `path` itself is on, not following a symlink.
fn device(path: &Path) -> Result<u64> {
    std::fs::symlink_metadata(path)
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

    // A mounted remote (fs, SMB, SFTP by password) has a real local path,
    // changed locally, so recursion and sudo work there too.
    if let Some(local) = at.provider().local_path(at.inner()) {
        let local = local.to_string_lossy().into_owned();
        let result = backend::run(sudo_password, move |fs| fs.chmod(&local, mode, recursive)).await;

        if result.is_ok() {
            // Drop cached metadata so the new permissions show on refresh.
            at.forget();
        }

        return result;
    }

    // SFTP by key has no mount, and its SETSTAT changes one item only.
    if recursive {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Recursive permission changes aren't available over SFTP.",
        )
        .at(path));
    }

    at.provider().chmod(at.inner(), mode, false).await?;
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
