//! Local work: copying several items at once with the copier, or running
//! items one at a time.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread;

use super::affected::Before;
use super::{report, BatchItem, Op, Queued};
use crate::copier::{self, CopyItem};
use crate::error::Result;
use crate::jobs::JobCtx;
use crate::model::{ItemReport, Progress};

/// The latest progress of each item copying at once, summed into one.
pub(super) struct Combined(Mutex<Vec<Progress>>);

impl Combined {
    pub(super) fn new(items: usize) -> Self {
        Self(Mutex::new(vec![Progress::default(); items]))
    }

    /// Records `progress` for item `slot` and returns the batch's: every
    /// item's counts summed, and the current file of the item reporting.
    pub(super) fn update(&self, slot: usize, progress: Progress) -> Progress {
        let mut slots = self.0.lock().expect("copy progress lock poisoned");
        slots[slot] = progress.clone();

        Progress {
            processed_bytes: slots.iter().map(|item| item.processed_bytes).sum(),
            total_bytes: slots.iter().map(|item| item.total_bytes).sum(),
            processed_entries: slots.iter().map(|item| item.processed_entries).sum(),
            total_entries: slots.iter().map(|item| item.total_entries).sum(),
            current_path: progress.current_path,
            current_bytes: progress.current_bytes,
            current_total_bytes: progress.current_total_bytes,
        }
    }
}

/// Copies local items with the copier, up to `workers` items at once. A lone
/// item instead gets the workers for its own files.
pub(super) fn copy_natively(
    job: &JobCtx,
    items: Vec<Queued>,
    workers: usize,
) -> (Vec<ItemReport>, bool) {
    if items.is_empty() {
        return (Vec::new(), false);
    }

    let results = Mutex::new(vec![None; items.len()]);
    let combined = Combined::new(items.len());
    let next = AtomicUsize::new(0);
    let cancelled = AtomicBool::new(false);
    let threads = workers.max(1).min(items.len());

    thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while !cancelled.load(Ordering::Relaxed) {
                    let slot = next.fetch_add(1, Ordering::Relaxed);
                    let Some(Queued { index, item }) = items.get(slot) else {
                        break;
                    };

                    let before = Before::take(item);
                    let on_progress =
                        |progress| job.progress("copy", combined.update(slot, progress));
                    let checkpoint = |path: Option<&Path>| job.checkpoint(path);
                    let copy = [CopyItem::from(item)];
                    let result = if items.len() == 1 && workers > 1 {
                        copier::copy_parallel(&copy, workers, on_progress, checkpoint)
                    } else {
                        copier::copy_all(&copy, on_progress, checkpoint)
                    };

                    let affected = result.is_err() && before.changed(Op::Copy, item);
                    let (outcome, stopped) = report::outcome(
                        *index,
                        item.from.clone(),
                        Some(item.to.clone()),
                        result,
                        affected,
                    );

                    if stopped {
                        cancelled.store(true, Ordering::Relaxed);
                    }

                    results.lock().expect("copy result lock poisoned")[slot] = Some(outcome);
                }
            });
        }
    });

    let outcomes = results
        .into_inner()
        .expect("copy result lock poisoned")
        .into_iter()
        .flatten()
        .collect();
    (outcomes, cancelled.load(Ordering::Relaxed))
}

/// Runs `execute` on each item in turn, stopping at a cancel, and reports
/// `op` progress by items done.
pub(super) fn run_in_turn<E>(
    job: &JobCtx,
    op: Op,
    items: Vec<Queued>,
    mut execute: E,
) -> (Vec<ItemReport>, bool)
where
    E: FnMut(&BatchItem) -> Result<()>,
{
    let total = items.len() as u64;
    let mut outcomes = Vec::new();
    let mut completed = 0_u64;

    for Queued { index, item } in items {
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

        let before = Before::take(&item);
        let result = execute(&item);

        if result.is_ok() {
            completed = completed.saturating_add(1);
            job.progress(
                op.name(),
                Progress {
                    processed_entries: completed,
                    total_entries: total,
                    current_path: Some(item.to.clone()),
                    ..Progress::default()
                },
            );
        }

        let affected = result.is_err() && before.changed(op, &item);
        let (outcome, stopped) = report::outcome(index, item.from, Some(item.to), result, affected);
        outcomes.push(outcome);

        if stopped {
            return (outcomes, true);
        }
    }

    (outcomes, false)
}
