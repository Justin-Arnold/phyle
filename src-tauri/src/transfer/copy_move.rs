//! Copy and move batches: each item sorted by where it goes, then the remote
//! items, the items out of archives, and the local items run in turn.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use super::local_runner::{copy_natively, run_in_turn};
use super::remote_runner::{run_remote_items, RemoteItem, Route};
use super::report::Ledger;
use super::{affected, archive_side, BatchItem, Op, Queued};
use crate::archive::{self, ArchiveRef};
use crate::backend;
use crate::copier::{self, CopyItem};
use crate::drives::storage::Medium;
use crate::error::Result;
use crate::jobs::{self, JobCtx};
use crate::location::Location;
use crate::model::{BatchReport, ItemReport, Progress};
use crate::remote::{RemotePath, Remotes};

/// Copies each item, reporting progress to `job` and each item's outcome.
pub async fn copy(
    job: &JobCtx,
    remotes: &Remotes,
    items: Vec<BatchItem>,
    sudo_password: Option<String>,
    max_concurrency: Option<u32>,
) -> Result<BatchReport> {
    run(
        Op::Copy,
        job,
        remotes,
        items,
        sudo_password,
        max_concurrency,
    )
    .await
}

/// Moves each item, reporting progress to `job` and each item's outcome.
pub async fn relocate(
    job: &JobCtx,
    remotes: &Remotes,
    items: Vec<BatchItem>,
    sudo_password: Option<String>,
    max_concurrency: Option<u32>,
) -> Result<BatchReport> {
    run(
        Op::Move,
        job,
        remotes,
        items,
        sudo_password,
        max_concurrency,
    )
    .await
}

/// A batch's items by where they go, in batch order within each.
#[derive(Default)]
pub(super) struct Sorted {
    /// Items copied out of an archive to a local path.
    pub(super) archived: Vec<(Queued, ArchiveRef)>,
    pub(super) local: Vec<Queued>,
    pub(super) remote: Vec<RemoteItem>,
    /// Items refused before anything ran.
    pub(super) refused: Vec<ItemReport>,
}

/// Sorts a batch. Archives are read-only: only a copy out of one to a local
/// path runs, and any other item touching one is refused, naming its
/// archive side.
pub(super) fn sort(op: Op, items: Vec<BatchItem>) -> Sorted {
    let mut sorted = Sorted::default();

    for (index, item) in items.into_iter().enumerate() {
        if let Some(refusal) = archive_side(&item.from, &item.to).map(archive::read_only) {
            let extractable = op == Op::Copy
                && !Location::is_archive(&item.to)
                && RemotePath::parse(&item.to).is_none();

            match ArchiveRef::parse(&item.from).filter(|_| extractable) {
                Some(source) => sorted.archived.push((Queued { index, item }, source)),
                None => sorted.refused.push(ItemReport::error(
                    index,
                    item.from,
                    Some(item.to),
                    refusal,
                    false,
                )),
            }
            continue;
        }

        match Route::of(&item) {
            None => sorted.local.push(Queued { index, item }),
            Some(Ok(route)) => sorted.remote.push(RemoteItem::new(index, item, route)),
            Some(Err(error)) => sorted.refused.push(ItemReport::error(
                index,
                item.from,
                Some(item.to),
                error,
                false,
            )),
        }
    }

    sorted
}

async fn run(
    op: Op,
    job: &JobCtx,
    remotes: &Remotes,
    items: Vec<BatchItem>,
    sudo_password: Option<String>,
    max_concurrency: Option<u32>,
) -> Result<BatchReport> {
    let mut ledger = Ledger::of_items(&items);
    let total = items.len() as u64;
    let max_workers = max_concurrency.map(|value| value as usize);
    let Sorted {
        archived,
        local,
        remote,
        refused,
    } = sort(op, items);
    let processed = AtomicU64::new(0);

    ledger.add_all(refused);

    if !remote.is_empty() {
        let workers = Medium::Remote.workers(max_workers);
        let outcomes = run_remote_items(
            remotes,
            job,
            op,
            remote,
            workers,
            &processed,
            total,
            |done, of, label| {
                job.progress(
                    op.name(),
                    Progress {
                        processed_entries: done,
                        total_entries: of,
                        current_path: Some(label),
                        ..Progress::default()
                    },
                );
            },
        )
        .await;
        ledger.absorb(outcomes);
    }

    if !ledger.cancelled() && !archived.is_empty() {
        let indexes = archived
            .iter()
            .map(|(queued, _)| queued.index)
            .collect::<Vec<_>>();
        let start = processed.load(Ordering::Relaxed);
        let job = job.clone();

        match jobs::blocking(move || Ok(extract_all(&job, archived, start, total))).await {
            Ok(outcomes) => ledger.absorb(outcomes),
            Err(error) => ledger.fail_unreported(&error, indexes),
        }
    }

    if !ledger.cancelled() && !local.is_empty() {
        let workers = match op {
            Op::Copy => Medium::of(&local[0].item.to).workers(max_workers),
            Op::Move => 1,
        };
        let job = job.clone();
        let ran = backend::elevate(sudo_password, move |sudo| {
            Ok(match (op, sudo) {
                (_, Some(sudo)) => {
                    job.started(op.name());
                    run_in_turn(&job, op, local, |item| match op {
                        Op::Copy => sudo.copy(&item.from, &item.to, item.overwrite),
                        Op::Move => sudo.move_to(&item.from, &item.to, item.overwrite),
                    })
                }
                (Op::Copy, None) => copy_natively(&job, local, workers),
                (Op::Move, None) => run_in_turn(&job, op, local, |item| {
                    copier::move_all(
                        &[CopyItem::from(item)],
                        |progress| job.progress("move", progress),
                        |path| job.checkpoint(path),
                    )
                }),
            })
        })
        .await;

        match ran {
            Ok(outcomes) => ledger.absorb(outcomes),
            Err(error) => ledger.fail_rest(&error),
        }
    }

    ledger.finish()
}

/// Extracts each item out of its archive in turn, stopping at a cancel. A
/// failure counts as affected when it was to replace the destination, or
/// when a destination appeared.
fn extract_all(
    job: &JobCtx,
    items: Vec<(Queued, ArchiveRef)>,
    start: u64,
    total: u64,
) -> (Vec<ItemReport>, bool) {
    let mut outcomes = Vec::new();

    for (done, (Queued { index, item }, source)) in (start + 1..).zip(items) {
        if let Err(error) = job.checkpoint(None) {
            outcomes.push(ItemReport::stopped(
                index,
                item.from,
                Some(item.to),
                error,
                false,
            ));
            return (outcomes, true);
        }

        let existed = affected::exists(&item.to);

        match source.extract_to(Path::new(&item.to), item.overwrite) {
            Ok(()) => {
                job.progress(
                    "copy",
                    Progress {
                        processed_entries: done,
                        total_entries: total,
                        current_path: Some(item.to.clone()),
                        ..Progress::default()
                    },
                );
                outcomes.push(ItemReport::done(index, item.from, Some(item.to)));
            }
            Err(error) => {
                let affected = item.overwrite || (!existed && affected::exists(&item.to));
                outcomes.push(ItemReport::error(
                    index,
                    item.from,
                    Some(item.to),
                    error,
                    affected,
                ));
            }
        }
    }

    (outcomes, false)
}
