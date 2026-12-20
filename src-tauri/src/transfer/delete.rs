//! Deleting a batch, to the Trash or for good, and putting items back from
//! the Trash.

use std::fs;
use std::path::Path;

use super::affected::{self, remote_delete_affected};
use super::report::{self, Ledger};
use super::Disposal;
use crate::archive;
use crate::backend;
use crate::error::{Error, ErrorKind, Result};
use crate::jobs::{self, JobCtx, Phase};
use crate::location::Location;
use crate::model::{BatchReport, ItemReport};
use crate::paths;
use crate::provider::{self, Role};
use crate::remote::{RemoteRef, Remotes};

/// Deletes each path, to the Trash or for good, and reports each one. The
/// job can pause or stop between items, and inside a local folder deleted
/// for good, which counts what it holds first.
pub async fn delete(
    job: &JobCtx,
    remotes: &Remotes,
    paths: Vec<String>,
    disposal: Disposal,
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

    let walking = disposal == Disposal::Permanent && sudo_password.is_none();
    count(job, &local, remote.len(), walking).await;

    for (index, path, remote_path) in remote {
        if let Err(error) = job.wait(None).await {
            ledger.absorb((
                vec![ItemReport::stopped(index, path, None, error, false)],
                true,
            ));
            break;
        }

        let outcome = match delete_remote(remotes, remote_path).await {
            Ok(()) => ItemReport::done(index, path, None),
            Err(error) => {
                let affected = remote_delete_affected(&error);
                ItemReport::error(index, path, None, error, affected)
            }
        };
        job.ended(&outcome);
        ledger.add(outcome);
        job.meter().add(0, 1);
        job.report();
    }

    if !ledger.cancelled() && !local.is_empty() {
        let job = job.clone();
        let ran = match (disposal, sudo_password) {
            (Disposal::Trash, _) => jobs::blocking(move || Ok(trash_all(&job, local))).await,
            (Disposal::Permanent, Some(password)) => {
                backend::elevate(Some(password), move |sudo| {
                    let sudo = sudo
                        .expect("a password was given")
                        .stopped_by(job.control().cloned());
                    Ok(delete_all(&job, local, false, |path| sudo.delete(path)))
                })
                .await
            }
            (Disposal::Permanent, None) => {
                jobs::blocking(move || {
                    Ok(delete_all(&job, local, true, |path| {
                        remove_walking(&job, path)
                    }))
                })
                .await
            }
        };

        match ran {
            Ok(outcomes) => ledger.absorb(outcomes),
            Err(error) => ledger.fail_rest(&error),
        }
    }

    ledger.finish()
}

/// Sets the job's totals: each remote item and each local one counts one
/// entry, except a local item deleted entry by entry, which counts what it
/// holds. A cancel leaves the totals to the work itself.
async fn count(job: &JobCtx, local: &[(usize, String)], remote: usize, walking: bool) {
    job.phase(Phase::Counting);
    let local_entries = if walking {
        let job = job.clone();
        let paths = local
            .iter()
            .map(|(_, path)| path.clone())
            .collect::<Vec<_>>();
        jobs::blocking(move || {
            paths.iter().try_fold(0_u64, |total, path| {
                let entries = match paths::expand(path) {
                    Ok(path) => count_entries(&path, &job)?,
                    Err(_) => 1,
                };
                Ok(total.saturating_add(entries))
            })
        })
        .await
        .ok()
    } else {
        Some(local.len() as u64)
    };

    if let Some(local_entries) = local_entries {
        job.meter()
            .counted(0, local_entries.saturating_add(remote as u64));
    }
    job.phase(Phase::Working);
}

/// How many entries are at `path`, the item itself included, never
/// following a symlink. What can't be read counts as nothing more.
fn count_entries(path: &Path, job: &JobCtx) -> Result<u64> {
    let mut count = 0_u64;
    let mut pending = vec![path.to_path_buf()];

    while let Some(at) = pending.pop() {
        job.checkpoint(Some(&at))?;
        count = count.saturating_add(1);
        let is_folder = fs::symlink_metadata(&at).is_ok_and(|metadata| metadata.is_dir());
        if is_folder {
            if let Ok(children) = fs::read_dir(&at) {
                pending.extend(children.flatten().map(|child| child.path()));
            }
        }
    }

    Ok(count)
}

/// Deletes the local `path` for good, entry by entry, so the job can pause
/// or stop partway and counts each entry gone. The root folder is refused.
fn remove_walking(job: &JobCtx, path: &str) -> Result<()> {
    let path = paths::expand(path)?;
    if path.as_os_str().is_empty() || path == Path::new("/") {
        return Err(Error::new(
            ErrorKind::InvalidPath,
            "Refusing to delete the root directory.",
        )
        .at(path.to_string_lossy()));
    }

    backend::local::remove_each(
        &path,
        |at| job.checkpoint(Some(at)),
        |_| {
            job.meter().add(0, 1);
            job.report();
        },
    )
}

/// Deletes the remote item `item`, a folder with everything in it.
async fn delete_remote(remotes: &Remotes, item: RemoteRef) -> Result<()> {
    provider::open_remote(remotes, item, Role::Transfer)
        .await?
        .delete()
        .await
}

/// Moves each local path to the Trash, stopping between items when the job
/// is cancelled. The root folder is refused.
fn trash_all(job: &JobCtx, paths: Vec<(usize, String)>) -> (Vec<ItemReport>, bool) {
    let mut outcomes = Vec::new();

    for (index, typed) in paths {
        if let Err(error) = job.checkpoint(None) {
            outcomes.push(ItemReport::stopped(index, typed, None, error, false));
            return (outcomes, true);
        }
        let outcome = match job.recheck() {
            Ok(()) => trash_one(index, typed),
            Err(error) => ItemReport::error(index, typed, None, error, false),
        };
        job.ended(&outcome);
        outcomes.push(outcome);
        job.meter().add(0, 1);
        job.report();
    }

    (outcomes, false)
}

fn trash_one(index: usize, typed: String) -> ItemReport {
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
}

/// Deletes each local path for good with `remove`, stopping between items
/// when the job is cancelled. A failure counts as affected when the item
/// vanished or was a folder (part of which may be gone), unless sudo turned
/// the password down before anything ran. When `remove` counts each entry
/// it deletes (`walks`), an item counts nothing more; otherwise one entry.
pub(super) fn delete_all<R>(
    job: &JobCtx,
    paths: Vec<(usize, String)>,
    walks: bool,
    mut remove: R,
) -> (Vec<ItemReport>, bool)
where
    R: FnMut(&str) -> Result<()>,
{
    let mut outcomes = Vec::new();

    for (index, path) in paths {
        if let Err(error) = job.checkpoint(None) {
            outcomes.push(ItemReport::stopped(index, path, None, error, false));
            return (outcomes, true);
        }

        let existed = affected::exists(&path);
        let was_folder = affected::is_folder(&path);
        let result = job.recheck().and_then(|()| remove(&path));
        if !walks {
            job.meter().add(0, 1);
            job.report();
        }

        let refused = result.as_ref().is_err_and(|error| {
            matches!(
                error.kind,
                ErrorKind::SudoRejected | ErrorKind::SudoNeedsPassword
            )
        });
        let affected =
            result.is_err() && !refused && ((existed && !affected::exists(&path)) || was_folder);
        let (outcome, stopped) = report::outcome(index, path, None, result, affected);
        job.ended(&outcome);
        outcomes.push(outcome);
        if stopped {
            return (outcomes, true);
        }
    }

    (outcomes, false)
}

/// Puts local items back from the Trash, each from its newest deletion, all
/// at once: either every item comes back or none is reported done.
pub async fn restore(job: &JobCtx, paths: Vec<String>) -> Result<BatchReport> {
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

    job.wait(None).await?;
    job.meter().counted(0, paths.len() as u64);
    let mut ledger = Ledger::of_paths(&paths);
    let restoring = paths.clone();
    jobs::blocking(move || restore_all(restoring)).await?;
    job.meter().add(0, paths.len() as u64);
    ledger.add_all(
        paths
            .into_iter()
            .enumerate()
            .map(|(index, path)| ItemReport::done(index, path, None))
            .inspect(|outcome| job.ended(outcome)),
    );
    ledger.finish()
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
