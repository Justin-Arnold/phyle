//! Deleting a batch, to the Trash or for good, and putting items back from
//! the Trash.

use std::fs;
use std::path::Path;

use super::affected::{self, remote_delete_affected};
use super::report::Ledger;
use super::Disposal;
use crate::archive;
use crate::backend;
use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::location::Location;
use crate::model::{BatchReport, ItemReport};
use crate::paths;
use crate::provider::{self, Role};
use crate::remote::{RemoteRef, Remotes};

/// Deletes each path, permanently or to the Trash, and reports each one.
pub async fn delete(
    remotes: &Remotes,
    paths: Vec<String>,
    delete_mode: Option<Disposal>,
    sudo_password: Option<String>,
) -> Result<BatchReport> {
    let mut ledger = Ledger::of_paths(&paths);
    let mut local = Vec::new();
    let mut remote = Vec::new();

    for (index, path) in paths.into_iter().enumerate() {
        if Location::is_archive(&path) {
            let error = archive::read_only(&path);
            ledger.add(ItemReport::error(index, path, None, error, false));
        } else if let Some(remote_path) = RemoteRef::parse(&path) {
            remote.push((index, path, remote_path));
        } else {
            local.push((index, path));
        }
    }

    for (index, path, remote_path) in remote {
        ledger.add(match delete_remote(remotes, remote_path).await {
            Ok(()) => ItemReport::done(index, path, None),
            Err(error) => {
                let affected = remote_delete_affected(&error);
                ItemReport::error(index, path, None, error, affected)
            }
        });
    }

    if !local.is_empty() {
        let deleted = match delete_mode.unwrap_or_default() {
            Disposal::Trash => jobs::blocking(move || Ok(trash_all(local))).await,
            Disposal::Permanent => {
                backend::run(sudo_password, move |fs| {
                    Ok(delete_all(local, |path| fs.delete(path)))
                })
                .await
            }
        };

        match deleted {
            Ok(outcomes) => ledger.add_all(outcomes),
            Err(error) => ledger.fail_rest(&error),
        }
    }

    ledger.finish()
}

/// Deletes the remote item `item`, a folder with everything in it.
async fn delete_remote(remotes: &Remotes, item: RemoteRef) -> Result<()> {
    provider::open_remote(remotes, item, Role::Transfer)
        .await?
        .delete()
        .await
}

/// Moves each local path to the Trash. The root folder is refused.
fn trash_all(paths: Vec<(usize, String)>) -> Vec<ItemReport> {
    paths
        .into_iter()
        .map(|(index, typed)| {
            let path = match paths::expand(&typed) {
                Ok(path) => path,
                Err(error) => return ItemReport::error(index, typed, None, error, false),
            };

            if path.as_os_str().is_empty() || path == Path::new("/") {
                let error = Error::new(
                    ErrorKind::InvalidPath,
                    "Refusing to move the root directory to Trash.",
                )
                .at(path.to_string_lossy());
                return ItemReport::error(index, typed, None, error, false);
            }

            match trash::delete(&path) {
                Ok(()) => ItemReport::done(index, typed, None),
                Err(error) => {
                    let affected = fs::symlink_metadata(&path).is_err();
                    let error = Error::new(
                        ErrorKind::Trash,
                        format!("Unable to move item to Trash: {error}"),
                    )
                    .at(path.to_string_lossy());
                    ItemReport::error(index, typed, None, error, affected)
                }
            }
        })
        .collect()
}

/// Deletes each local path for good with `remove`. A failure counts as
/// affected when the item vanished or was a folder (part of which may be
/// gone), unless sudo turned the password down before anything ran.
pub(super) fn delete_all<R>(paths: Vec<(usize, String)>, mut remove: R) -> Vec<ItemReport>
where
    R: FnMut(&str) -> Result<()>,
{
    paths
        .into_iter()
        .map(|(index, path)| {
            let existed = affected::exists(&path);
            let was_folder = affected::is_folder(&path);

            match remove(&path) {
                Ok(()) => ItemReport::done(index, path, None),
                Err(error) => {
                    let refused = matches!(
                        error.kind,
                        ErrorKind::SudoRejected | ErrorKind::SudoNeedsPassword
                    );
                    let affected =
                        !refused && ((existed && !affected::exists(&path)) || was_folder);
                    ItemReport::error(index, path, None, error, affected)
                }
            }
        })
        .collect()
}

/// Puts local items back from the Trash, each from its newest deletion.
pub async fn restore(paths: Vec<String>) -> Result<()> {
    if let Some(path) = paths
        .iter()
        .find(|path| Location::is_archive(path) || Location::is_remote(path))
    {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Restoring from Trash is available for local items only.",
        )
        .at(path.clone()));
    }

    jobs::blocking(move || restore_all(paths)).await
}

fn restore_all(paths: Vec<String>) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }

    let trashed = trash::os_limited::list().map_err(|error| {
        Error::new(
            ErrorKind::Trash,
            format!("Unable to read the Trash: {error}"),
        )
    })?;

    let picked = paths
        .iter()
        .map(|path| {
            let original = paths::expand(path)?;

            trashed
                .iter()
                .filter(|item| item.original_path() == original)
                .max_by_key(|item| item.time_deleted)
                .cloned()
                .ok_or_else(|| {
                    Error::new(
                        ErrorKind::Missing,
                        "This item is no longer in the Trash and cannot be restored.",
                    )
                    .at(original.to_string_lossy())
                })
        })
        .collect::<Result<Vec<_>>>()?;

    trash::os_limited::restore_all(picked).map_err(|error| {
        Error::new(
            ErrorKind::Trash,
            format!("Unable to restore from Trash: {error}"),
        )
    })
}
