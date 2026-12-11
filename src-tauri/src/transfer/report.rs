//! Each item's outcome as a batch runs, and the report and result the batch
//! ends with.

use std::collections::HashMap;

use super::BatchItem;
use crate::error::{Error, ErrorKind, Result};
use crate::model::{BatchReport, ItemReport, ItemStatus};

/// The report for one item that ran, and whether a cancel stopped it.
pub(super) fn outcome(
    index: usize,
    from: String,
    to: Option<String>,
    result: Result<()>,
    affected: bool,
) -> (ItemReport, bool) {
    match result {
        Ok(()) => (ItemReport::done(index, from, to), false),
        Err(error) if error.kind == ErrorKind::Cancelled => {
            (ItemReport::stopped(index, from, to, error, affected), true)
        }
        Err(error) => (ItemReport::error(index, from, to, error, affected), false),
    }
}

/// The outcomes of one batch as they come in, against the batch's items.
pub(super) struct Ledger {
    /// Each item's `from` and `to`, in batch order.
    items: Vec<(String, Option<String>)>,
    outcomes: Vec<ItemReport>,
    cancelled: bool,
}

impl Ledger {
    pub(super) fn of_items(items: &[BatchItem]) -> Self {
        Self::new(
            items
                .iter()
                .map(|item| (item.from.clone(), Some(item.to.clone())))
                .collect(),
        )
    }

    pub(super) fn of_paths(paths: &[String]) -> Self {
        Self::new(paths.iter().map(|path| (path.clone(), None)).collect())
    }

    fn new(items: Vec<(String, Option<String>)>) -> Self {
        Self {
            items,
            outcomes: Vec::new(),
            cancelled: false,
        }
    }

    pub(super) fn cancelled(&self) -> bool {
        self.cancelled
    }

    pub(super) fn add(&mut self, outcome: ItemReport) {
        self.outcomes.push(outcome);
    }

    pub(super) fn add_all(&mut self, outcomes: impl IntoIterator<Item = ItemReport>) {
        self.outcomes.extend(outcomes);
    }

    /// Takes in a stage's outcomes and whether a cancel stopped it.
    pub(super) fn absorb(&mut self, (outcomes, cancelled): (Vec<ItemReport>, bool)) {
        self.outcomes.extend(outcomes);
        self.cancelled |= cancelled;
    }

    /// Fails each item in `indexes` that has no outcome yet with `error`, as
    /// affected: the stage that ran it didn't say how far it got.
    pub(super) fn fail_unreported(
        &mut self,
        error: &Error,
        indexes: impl IntoIterator<Item = usize>,
    ) {
        for index in indexes {
            if self.outcomes.iter().any(|outcome| outcome.index == index) {
                continue;
            }

            let (from, to) = &self.items[index];
            self.outcomes.push(ItemReport::error(
                index,
                from.clone(),
                to.clone(),
                error.clone(),
                true,
            ));
        }
    }

    /// [`Ledger::fail_unreported`] for every item of the batch.
    pub(super) fn fail_rest(&mut self, error: &Error) {
        self.fail_unreported(error, 0..self.items.len());
    }

    pub(super) fn finish(self) -> Result<BatchReport> {
        settle(collate(&self.items, self.outcomes, self.cancelled))
    }
}

/// One report per item, in batch order: its outcome, the last one when it
/// has several, else not started. An outcome for no item is a slip in the
/// code that ran it: it's logged and left out.
pub(super) fn collate(
    items: &[(String, Option<String>)],
    outcomes: Vec<ItemReport>,
    cancelled: bool,
) -> BatchReport {
    let mut by_index = outcomes
        .into_iter()
        .map(|outcome| (outcome.index, outcome))
        .collect::<HashMap<_, _>>();
    let reports = items
        .iter()
        .enumerate()
        .map(|(index, (from, to))| {
            by_index
                .remove(&index)
                .unwrap_or_else(|| ItemReport::unstarted(index, from.clone(), to.clone()))
        })
        .collect();
    for (index, outcome) in by_index {
        eprintln!(
            "phyle: a batch of {} items got an outcome for item {index} ({}), which it doesn't have",
            items.len(),
            outcome.from
        );
    }

    BatchReport::new(reports, cancelled)
}

/// A complete batch as success. Otherwise an error carrying the batch: a
/// cancel first; else the one error as it is; else one
/// [`ErrorKind::Partial`] counting the unfinished items and naming the first
/// error.
pub(super) fn settle(batch: BatchReport) -> Result<BatchReport> {
    if batch.all_done() {
        return Ok(batch);
    }

    if batch.cancelled {
        let path = batch
            .items
            .iter()
            .find(|item| item.status == ItemStatus::Cancelled)
            .and_then(|item| item.errors.first())
            .and_then(|error| error.path.clone());

        return Err(
            Error::new(ErrorKind::Cancelled, "The file operation was cancelled.")
                .with_path(path)
                .with_batch(batch),
        );
    }

    match problem(&batch.items) {
        Some(error) => Err(error.with_batch(batch)),
        None => Ok(batch),
    }
}

/// What went wrong with the items not completed, as one error: the error as
/// it is when only one item is unfinished, else one [`ErrorKind::Partial`]
/// counting them and naming the first error, so items that never started
/// aren't hidden behind one that failed. `None` when every item completed.
pub(crate) fn problem<'a>(items: impl IntoIterator<Item = &'a ItemReport>) -> Option<Error> {
    let unfinished = items
        .into_iter()
        .filter(|item| item.status != ItemStatus::Completed)
        .collect::<Vec<_>>();
    if unfinished.is_empty() {
        return None;
    }
    let errors = unfinished
        .iter()
        .flat_map(|item| item.errors.iter())
        .collect::<Vec<_>>();

    let error = match errors.as_slice() {
        [only] if unfinished.len() == 1 => {
            Error::new(only.kind, only.message.clone()).with_path(only.path.clone())
        }
        [first, ..] => Error::new(
            ErrorKind::Partial,
            format!(
                "{} items could not be completed. First error: {}",
                unfinished.len(),
                first.message
            ),
        )
        .with_path(first.path.clone()),
        [] => Error::new(
            ErrorKind::Partial,
            format!("{} items could not be completed.", unfinished.len()),
        ),
    };

    Some(error)
}
