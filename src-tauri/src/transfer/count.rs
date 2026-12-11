//! Counting a copy or move before it runs, so its totals stay put while it
//! does: the bytes and entries of each item's source.

use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::copy_move::Sorted;
use super::remote_runner::Route;
use super::Op;
use crate::copier;
use crate::error::ErrorKind;
use crate::jobs::{self, JobCtx, Phase, TransferControl};
use crate::provider::{self, Role};
use crate::remote::Remotes;

/// Counts `sorted` and sets the job's totals. An item that can't be counted
/// counts as one entry. Run as root, local items count one entry each,
/// since what root can read may not be readable here. A move that stays on
/// its filesystem is a rename, one entry. A cancel or a failure stops the
/// counting and leaves the totals to the work itself.
pub(super) async fn count(
    job: &JobCtx,
    remotes: &Remotes,
    op: Op,
    sorted: &Sorted,
    elevated: bool,
) {
    job.phase(Phase::Counting);
    if let Some((bytes, entries)) = counted(job, remotes, op, sorted, elevated).await {
        job.meter().counted(bytes, entries);
    }
    job.phase(Phase::Working);
}

async fn counted(
    job: &JobCtx,
    remotes: &Remotes,
    op: Op,
    sorted: &Sorted,
    elevated: bool,
) -> Option<(u64, u64)> {
    let ctl = TransferControl::of(job);
    let mut bytes = 0_u64;
    let mut entries = 0_u64;
    let mut local = Vec::new();

    for item in &sorted.remote {
        match &item.route {
            Route::Across { from, .. } | Route::Down { from, .. } => {
                let found = match provider::open_remote(remotes, from.clone(), Role::Transfer).await
                {
                    Ok(at) => at
                        .count(&ctl)
                        .await
                        .map(|counted| (counted.bytes, counted.entries)),
                    Err(error) => Err(error),
                };
                match found {
                    Ok((more, items)) => {
                        bytes = bytes.saturating_add(more);
                        entries = entries.saturating_add(items);
                    }
                    Err(error) if error.kind == ErrorKind::Cancelled => return None,
                    Err(_) => entries = entries.saturating_add(1),
                }
            }
            Route::Up { from, symlinks, .. } => local.push((from.clone(), None, *symlinks)),
        }
    }

    for queued in &sorted.local {
        match (
            crate::paths::expand(&queued.item.from),
            crate::paths::expand(&queued.item.to),
        ) {
            (Ok(from), Ok(to)) => local.push((from, Some(to), queued.item.symlink_mode)),
            _ => entries = entries.saturating_add(1),
        }
    }
    // A copy out of an archive counts its bytes, and one entry to a local
    // path or each entry its upload sends.
    let archived = sorted
        .archived
        .iter()
        .map(|(_, source)| (source.clone(), false))
        .chain(
            sorted
                .archived_up
                .iter()
                .map(|(_, source, _)| (source.clone(), true)),
        )
        .collect::<Vec<_>>();

    let job = job.clone();
    let (more, items) = jobs::blocking(move || {
        let mut bytes = 0_u64;
        let mut entries = 0_u64;
        for (source, uploaded) in archived {
            job.checkpoint(None)?;
            let (more, items) = match source.measure() {
                Ok((more, items)) => (more, if uploaded { items } else { 1 }),
                Err(_) => (0, 1),
            };
            bytes = bytes.saturating_add(more);
            entries = entries.saturating_add(items);
        }
        for (from, to, symlinks) in local {
            let (more, items) = if (elevated && to.is_some())
                || (op == Op::Move && to.as_deref().is_some_and(|to| same_filesystem(&from, to)))
            {
                (0, 1)
            } else {
                match copier::size_of(&from, symlinks, |path| job.checkpoint(path)) {
                    Ok(size) => size,
                    Err(error) if error.kind == ErrorKind::Cancelled => return Err(error),
                    Err(_) => (0, 1),
                }
            };
            bytes = bytes.saturating_add(more);
            entries = entries.saturating_add(items);
        }
        Ok((bytes, entries))
    })
    .await
    .ok()?;

    Some((bytes.saturating_add(more), entries.saturating_add(items)))
}

/// Whether `from` and the folder `to` goes in are on one filesystem: the
/// folder where it really is, `from` as itself, since a link moves as one.
fn same_filesystem(from: &Path, to: &Path) -> bool {
    let from_device = std::fs::symlink_metadata(from).map(|metadata| metadata.dev());
    let device = |path: &Path| std::fs::metadata(path).map(|metadata| metadata.dev());
    match (from_device, to.parent().map(device)) {
        (Ok(from), Some(Ok(to))) => from == to,
        _ => false,
    }
}
