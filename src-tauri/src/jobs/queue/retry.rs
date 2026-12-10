//! Running a failed job's items again: the ones it left untouched, or with
//! a sudo password, the ones denied access. Each item's new outcome goes
//! back in its place in the job's report.

use super::request::{Delete, JobRequest, Transfer};
use super::state::Outcome;
use crate::error::{Error, ErrorKind, Result};
use crate::location::Location;
use crate::model::{BatchReport, ItemReport, ItemStatus};
use crate::transfer::BatchItem;

/// What a retry runs: the request for just the chosen items, and where
/// each sits in the job's report.
pub(super) struct Again {
    pub(super) request: JobRequest,
    pub(super) positions: Vec<usize>,
}

/// The report a retry merges into: a batch's, or a sync's copies.
pub(super) fn report_of(outcome: &Outcome) -> Option<&BatchReport> {
    match outcome {
        Outcome::Batch { report } => Some(report),
        Outcome::Synced { copied, .. } => Some(copied),
        _ => None,
    }
}

/// Whether a retry would run anything.
pub(super) fn can_retry(request: &JobRequest, outcome: Option<&Outcome>) -> bool {
    retryable_kind(request)
        && outcome
            .and_then(report_of)
            .is_some_and(|report| !retryable(report).is_empty())
}

fn retryable_kind(request: &JobRequest) -> bool {
    matches!(
        request,
        JobRequest::Copy(_) | JobRequest::Move(_) | JobRequest::Delete(_) | JobRequest::Sync(_)
    )
}

/// The positions of the items safe to run again: those not completed that
/// were left untouched, so nothing is done twice.
pub(super) fn retryable(report: &BatchReport) -> Vec<usize> {
    positions(report, |item| {
        item.status != ItemStatus::Completed && !item.affected
    })
}

/// The positions of the items a sudo retry runs: those that failed only
/// because access was denied, and were left untouched.
pub(super) fn denied(report: &BatchReport) -> Vec<usize> {
    positions(report, |item| {
        item.status == ItemStatus::Failed
            && !item.affected
            && !item.errors.is_empty()
            && item
                .errors
                .iter()
                .all(|error| error.kind == ErrorKind::Denied)
    })
}

fn positions(report: &BatchReport, keep: impl Fn(&ItemReport) -> bool) -> Vec<usize> {
    report
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| keep(item))
        .map(|(position, _)| position)
        .collect()
}

/// The retry of a job that ran `request` and ended with `outcome`; `sudo`
/// says whether it runs as root.
pub(super) fn again(request: &JobRequest, outcome: Option<&Outcome>, sudo: bool) -> Result<Again> {
    let report = outcome
        .and_then(report_of)
        .filter(|_| retryable_kind(request))
        .ok_or_else(nothing_to_retry)?;
    let positions = if sudo {
        denied(report)
    } else {
        retryable(report)
    };
    if positions.is_empty() {
        return Err(nothing_to_retry());
    }

    let request = match request {
        JobRequest::Copy(transfer) => JobRequest::Copy(chosen(transfer, report, &positions)),
        JobRequest::Move(transfer) => JobRequest::Move(chosen(transfer, report, &positions)),
        JobRequest::Sync(sync) => JobRequest::Copy(chosen(
            &Transfer {
                items: sync.items.clone(),
                max_concurrency: sync.max_concurrency,
            },
            report,
            &positions,
        )),
        JobRequest::Delete(delete) => JobRequest::Delete(Delete {
            paths: positions
                .iter()
                .map(|&position| report.items[position].from.clone())
                .collect(),
            disposal: delete.disposal,
        }),
        _ => return Err(nothing_to_retry()),
    };

    if sudo && !request.paths().iter().all(|path| is_local(path)) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Only items on this computer can be tried again as an administrator.",
        ));
    }

    Ok(Again { request, positions })
}

/// The items of `transfer` at `positions` in `report`, found by where they
/// go from and to, since a sync's report numbers only the copies it ran.
fn chosen(transfer: &Transfer, report: &BatchReport, positions: &[usize]) -> Transfer {
    let items = positions
        .iter()
        .map(|&position| {
            let reported = &report.items[position];
            let to = reported.to.clone().unwrap_or_default();
            transfer
                .items
                .iter()
                .find(|item| item.from == reported.from && item.to == to)
                .cloned()
                .unwrap_or_else(|| BatchItem {
                    from: reported.from.clone(),
                    to,
                    overwrite: false,
                    symlink_mode: Default::default(),
                })
        })
        .collect();

    Transfer {
        items,
        max_concurrency: transfer.max_concurrency,
    }
}

pub(super) fn is_local(path: &str) -> bool {
    matches!(Location::parse(path), Location::Local(_))
}

fn nothing_to_retry() -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        "This job has no items that can be tried again.",
    )
}

/// `first` with the items at `positions` replaced, in turn, by the items of
/// `retry`, which ran just those items in that order. Each keeps its place
/// and index in `first`.
pub(super) fn merge(first: &BatchReport, positions: &[usize], retry: &BatchReport) -> BatchReport {
    let mut items = first.items.clone();
    for (step, &position) in positions.iter().enumerate() {
        if let (Some(again), Some(before)) = (retry.items.get(step), items.get(position)) {
            let index = before.index;
            items[position] = ItemReport {
                index,
                ..again.clone()
            };
        }
    }

    BatchReport {
        items,
        cancelled: first.cancelled || retry.cancelled,
    }
}

/// `outcome`, the job's last, with a retry's report merged in.
pub(super) fn merged(outcome: &Outcome, positions: &[usize], retry: &BatchReport) -> Outcome {
    match outcome {
        Outcome::Synced { trashed, copied } => Outcome::Synced {
            trashed: trashed.clone(),
            copied: merge(copied, positions, retry),
        },
        Outcome::Batch { report } => Outcome::Batch {
            report: merge(report, positions, retry),
        },
        other => other.clone(),
    }
}
