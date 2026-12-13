//! Remote work: where each remote item goes, and running a batch of them a
//! few at a time.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use futures::stream::{self, StreamExt};

use super::affected::{Before, Snapshot};
use super::{report, BatchItem, Op};
use crate::copier::Symlinks;
use crate::error::Result;
use crate::jobs::{JobCtx, TransferControl};
use crate::model::ItemReport;
use crate::paths;
use crate::remote::{RemoteRef, Remotes};

/// Where a remote item goes.
pub(super) enum Route {
    /// From a remote to a remote, the same one or another.
    Across { from: RemoteRef, to: RemoteRef },
    /// From a remote to a local path.
    Down { from: RemoteRef, to: PathBuf },
    /// From a local path to a remote.
    Up {
        from: PathBuf,
        to: RemoteRef,
        symlinks: Symlinks,
    },
}

impl Route {
    /// The route of `item` when either side is on a remote. A local side
    /// that can't be expanded is an error.
    pub(super) fn of(item: &BatchItem) -> Option<Result<Self>> {
        match (RemoteRef::parse(&item.from), RemoteRef::parse(&item.to)) {
            (Some(from), Some(to)) => Some(Ok(Self::Across { from, to })),
            (Some(from), None) => Some(paths::expand(&item.to).map(|to| Self::Down { from, to })),
            (None, Some(to)) => Some(paths::expand(&item.from).map(|from| Self::Up {
                from,
                to,
                symlinks: item.symlink_mode,
            })),
            (None, None) => None,
        }
    }
}

/// One remote item of a batch, sorted up front so the batch can run several
/// at once.
pub(super) struct RemoteItem {
    pub(super) index: usize,
    pub(super) route: Route,
    pub(super) overwrite: bool,
    pub(super) from: String,
    pub(super) to: String,
    /// The path progress shows as the current item: a remote destination as
    /// its URI, a local one as typed.
    pub(super) label: String,
}

impl RemoteItem {
    pub(super) fn new(index: usize, item: BatchItem, route: Route) -> Self {
        let label = match &route {
            Route::Across { to, .. } | Route::Up { to, .. } => to.uri(),
            Route::Down { .. } => item.to.clone(),
        };

        Self {
            index,
            route,
            overwrite: item.overwrite,
            from: item.from,
            to: item.to,
            label,
        }
    }

    /// Snapshots of the task's local side.
    fn before(&self) -> Before {
        match &self.route {
            Route::Up { from, .. } => Before {
                source: Snapshot::take(&from.to_string_lossy()),
                destination: None,
            },
            Route::Down { to, .. } => Before {
                source: None,
                destination: Snapshot::take(&to.to_string_lossy()),
            },
            Route::Across { .. } => Before::default(),
        }
    }

    async fn run(&self, remotes: &Remotes, op: Op, ctl: &TransferControl) -> Result<()> {
        let overwrite = self.overwrite;

        match (&self.route, op) {
            (Route::Across { from, to }, Op::Copy) => {
                remotes
                    .copy_with(from.clone(), to.clone(), overwrite, ctl)
                    .await
            }
            (Route::Across { from, to }, Op::Move) => {
                remotes
                    .relocate_with(from.clone(), to.clone(), overwrite, ctl)
                    .await
            }
            (Route::Down { from, to }, Op::Copy) => {
                remotes
                    .download_with(from.clone(), to, overwrite, ctl)
                    .await
            }
            (Route::Down { from, to }, Op::Move) => {
                remotes
                    .move_download_with(from.clone(), to, overwrite, ctl)
                    .await
            }
            (Route::Up { from, to, symlinks }, Op::Copy) => {
                remotes
                    .upload_with(from, to.clone(), overwrite, *symlinks, ctl)
                    .await
            }
            (Route::Up { from, to, symlinks }, Op::Move) => {
                remotes
                    .move_upload_with(from, to.clone(), overwrite, *symlinks, ctl)
                    .await
            }
        }
    }
}

/// Runs remote tasks, up to `concurrency` at once. The futures take turns on
/// one task (`buffer_unordered`), so only network waits overlap. A failed
/// item doesn't stop the others; a cancel does, before an item starts or
/// inside one, and a pause waits in either place. Each finished item counts towards `processed` and is reported to
/// `on_progress` with the batch's `total`.
pub(super) async fn run_remote_items<P>(
    remotes: &Remotes,
    job: &JobCtx,
    op: Op,
    tasks: Vec<RemoteItem>,
    concurrency: usize,
    processed: &AtomicU64,
    total: u64,
    on_progress: P,
) -> (Vec<ItemReport>, bool)
where
    P: Fn(u64, u64, String),
{
    let on_progress = &on_progress;
    let ctl = &TransferControl::of(job);

    // Each future owns its task rather than borrowing it, which keeps the
    // command's future `Send` without higher-ranked lifetimes.
    let results: Vec<(ItemReport, bool)> = stream::iter(tasks)
        .map(|task| async move {
            if job.wait(None).await.is_err() {
                return (
                    ItemReport::unstarted(task.index, task.from, Some(task.to)),
                    true,
                );
            }

            let before = task.before();
            let ctl = &ctl.clone().staged(job.stage_name(&task.from, &task.to));
            let result = task.run(remotes, op, ctl).await;

            if result.is_ok() {
                let done = processed.fetch_add(1, Ordering::Relaxed) + 1;
                on_progress(done, total, task.label.clone());
            }

            let affected = result
                .as_ref()
                .is_err_and(|error| task.affected(error, op, &before));
            let ended = report::outcome(task.index, task.from, Some(task.to), result, affected);
            job.ended(&ended.0);
            ended
        })
        .buffer_unordered(concurrency.max(1))
        .collect()
        .await;

    let cancelled = results.iter().any(|(_, cancelled)| *cancelled);
    let mut outcomes = results
        .into_iter()
        .map(|(outcome, _)| outcome)
        .collect::<Vec<_>>();
    outcomes.sort_by_key(|outcome| outcome.index);
    (outcomes, cancelled)
}
