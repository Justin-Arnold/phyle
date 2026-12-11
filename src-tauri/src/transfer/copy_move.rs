//! Copy and move batches: each item sorted by where it goes, then the remote
//! items, the items out of archives, and the local items run in turn.

use std::path::Path;
use std::sync::atomic::AtomicU64;

use super::local_runner::{copy_natively, run_in_turn};
use super::remote_runner::{run_remote_items, RemoteItem, Route};
use super::report::{self, Ledger};
use super::{affected, archive_side, BatchItem, Op, Queued};
use crate::archive::{self, ArchiveRef};
use crate::backend;
use crate::copier::{self, CopyItem};
use crate::drives::storage::Medium;
use crate::error::Result;
use crate::jobs::{self, JobCtx, TransferControl};
use crate::location::Location;
use crate::model::{BatchReport, ItemReport};
use crate::remote::staging::{self, Workspace};
use crate::remote::{RemoteRef, Remotes};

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
    /// Items copied out of an archive to a remote: extracted to a
    /// workspace, then uploaded.
    pub(super) archived_up: Vec<(Queued, ArchiveRef, RemoteRef)>,
    pub(super) local: Vec<Queued>,
    pub(super) remote: Vec<RemoteItem>,
    /// Items refused before anything ran.
    pub(super) refused: Vec<ItemReport>,
}

/// Sorts a batch. Archives are read-only: only a copy out of one, to a local
/// path or a remote, runs, and any other item touching one is refused,
/// naming its archive side.
pub(super) fn sort(op: Op, items: Vec<BatchItem>) -> Sorted {
    let mut sorted = Sorted::default();

    for (index, item) in items.into_iter().enumerate() {
        if let Some(refusal) = archive_side(&item.from, &item.to).map(archive::read_only) {
            let extractable = op == Op::Copy && !Location::is_archive(&item.to);

            match ArchiveRef::parse(&item.from).filter(|_| extractable) {
                Some(source) => match RemoteRef::parse(&item.to) {
                    Some(target) => {
                        sorted
                            .archived_up
                            .push((Queued { index, item }, source, target));
                    }
                    None => sorted.archived.push((Queued { index, item }, source)),
                },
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
    let sorted = sort(op, items);
    super::count::count(job, remotes, op, &sorted, sudo_password.is_some()).await;
    let Sorted {
        archived,
        archived_up,
        local,
        remote,
        refused,
    } = sorted;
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
            // Each remote transfer counts its own bytes and entries; a
            // finished item only says what it was.
            |_done, _of, label| {
                job.meter().current(Some(label), 0, 0);
                job.report();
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
        let job = job.clone();

        match jobs::blocking(move || Ok(extract_all(&job, archived))).await {
            Ok(outcomes) => ledger.absorb(outcomes),
            Err(error) => ledger.fail_unreported(&error, indexes),
        }
    }

    if !ledger.cancelled() && !archived_up.is_empty() {
        ledger.absorb(extract_up(job, remotes, archived_up).await);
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
                    let sudo = sudo.stopped_by(job.control().cloned());
                    job.started();
                    run_in_turn(&job, op, local, |item| {
                        let stage = job.stage_prefix(&item.from, &item.to);
                        match op {
                            Op::Copy => sudo.copy_staged(
                                &item.from,
                                &item.to,
                                item.overwrite,
                                stage.as_deref(),
                            ),
                            Op::Move => sudo.move_staged(
                                &item.from,
                                &item.to,
                                item.overwrite,
                                stage.as_deref(),
                            ),
                        }
                    })
                }
                (Op::Copy, None) => copy_natively(&job, local, workers),
                (Op::Move, None) => run_in_turn(&job, op, local, |item| {
                    copier::move_all(
                        &[CopyItem {
                            stage: job.stage_name(&item.from, &item.to),
                            placing: job.placing_for(&item.from, &item.to),
                            ..CopyItem::from(item)
                        }],
                        |progress| job.progress(progress),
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
fn extract_all(job: &JobCtx, items: Vec<(Queued, ArchiveRef)>) -> (Vec<ItemReport>, bool) {
    let mut outcomes = Vec::new();

    for (Queued { index, item }, source) in items {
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
        let stage = job.stage_name(&item.from, &item.to);
        let result = source.extract_each(
            Path::new(&item.to),
            item.overwrite,
            stage.as_deref(),
            |output| {
                job.checkpoint(Some(output))?;
                job.meter()
                    .current(Some(output.to_string_lossy().into_owned()), 0, 0);
                job.report();
                Ok(())
            },
            |bytes| {
                job.meter().add(bytes, 0);
                job.report();
                job.checkpoint(None)
            },
        );
        if result.is_ok() {
            job.meter().add(0, 1);
            job.report();
        }

        let affected =
            result.is_err() && (item.overwrite || (!existed && affected::exists(&item.to)));
        let (outcome, stopped) = report::outcome(index, item.from, Some(item.to), result, affected);
        job.ended(&outcome);
        outcomes.push(outcome);
        if stopped {
            return (outcomes, true);
        }
    }

    (outcomes, false)
}

/// Copies each item out of its archive into a workspace, then uploads the
/// copy to its remote destination, in turn, stopping at a cancel. The
/// upload counts the bytes; a failure counts as affected only once the
/// upload has started.
async fn extract_up(
    job: &JobCtx,
    remotes: &Remotes,
    items: Vec<(Queued, ArchiveRef, RemoteRef)>,
) -> (Vec<ItemReport>, bool) {
    let ctl = TransferControl::of(job);
    let mut outcomes = Vec::new();

    for (Queued { index, item }, source, target) in items {
        if let Err(error) = job.check(None) {
            outcomes.push(ItemReport::stopped(
                index,
                item.from,
                Some(item.to),
                error,
                false,
            ));
            return (outcomes, true);
        }

        let mut uploading = false;
        let result = async {
            let workspace = Workspace::new("archive-copy")?;
            let copy = workspace.child(&staging::leaf_name(&target, "item"));
            let extract_job = job.clone();
            let extracted = copy.clone();
            jobs::blocking(move || {
                source.extract_each(
                    &extracted,
                    false,
                    None,
                    |output| extract_job.checkpoint(Some(output)),
                    |_| extract_job.checkpoint(None),
                )
            })
            .await?;
            uploading = true;
            remotes
                .upload_with(&copy, target, item.overwrite, item.symlink_mode, &ctl)
                .await
        }
        .await;

        let affected = result.is_err() && uploading;
        let (outcome, stopped) = report::outcome(index, item.from, Some(item.to), result, affected);
        job.ended(&outcome);
        outcomes.push(outcome);
        if stopped {
            return (outcomes, true);
        }
    }

    (outcomes, false)
}
