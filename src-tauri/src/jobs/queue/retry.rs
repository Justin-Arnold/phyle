//! Running a failed job's items again: the ones it left untouched, or with
//! a sudo password, the ones denied access. Each item's new outcome goes
//! back in its place in the job's report. A sync tries again its Trash
//! moves too, and the copies they held back.

use std::collections::HashSet;

use super::request::{Delete, FolderSync, JobRequest, Transfer};
use super::state::Outcome;
use crate::error::{Error, ErrorKind, Result};
use crate::location::Location;
use crate::model::{BatchReport, ItemReport, ItemStatus};
use crate::transfer::BatchItem;

/// What a retry runs: the request for just the chosen items, and where
/// each sits in the job's report. A sync's are found by what they are
/// instead, since some it runs never ran before.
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
    again(request, outcome, false).is_ok()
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
    if let (JobRequest::Sync(sync), Some(Outcome::Synced { trashed, copied })) = (request, outcome)
    {
        return sync_again(sync, trashed, copied, sudo);
    }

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

/// A sync's retry. Without sudo: the Trash moves that failed untouched, the
/// copies that failed untouched, and the copies those Trash moves held
/// back, which never ran. With sudo, which runs only the copies as root:
/// the copies denied access.
fn sync_again(
    sync: &FolderSync,
    trashed: &BatchReport,
    copied: &BatchReport,
    sudo: bool,
) -> Result<Again> {
    let trash = if sudo {
        Vec::new()
    } else {
        retryable(trashed)
            .into_iter()
            .map(|position| trashed.items[position].from.clone())
            .collect()
    };
    let positions = if sudo {
        denied(copied)
    } else {
        retryable(copied)
    };
    let all = Transfer {
        items: sync.items.clone(),
        max_concurrency: sync.max_concurrency,
    };
    let mut items = chosen(&all, copied, &positions).items;

    let trashing = trash.iter().map(String::as_str).collect::<HashSet<_>>();
    let ran = copied
        .items
        .iter()
        .map(|item| (item.from.as_str(), item.to.as_deref().unwrap_or_default()))
        .collect::<HashSet<_>>();
    items.extend(
        sync.items
            .iter()
            .filter(|item| {
                trashing.contains(item.to.as_str())
                    && !ran.contains(&(item.from.as_str(), item.to.as_str()))
            })
            .cloned(),
    );

    if trash.is_empty() && items.is_empty() {
        return Err(nothing_to_retry());
    }
    let request = JobRequest::Sync(FolderSync {
        trash,
        items,
        max_concurrency: sync.max_concurrency,
    });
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

/// `first` with each item of `retry` in the place of the item that went
/// from and to the same paths, keeping its index; one that wasn't in
/// `first` goes at the end, with the next index.
pub(super) fn merge_by_item(first: &BatchReport, retry: &BatchReport) -> BatchReport {
    let mut items = first.items.clone();
    for again in &retry.items {
        let place = items
            .iter()
            .position(|before| before.from == again.from && before.to == again.to);
        match place {
            Some(place) => {
                let index = items[place].index;
                items[place] = ItemReport {
                    index,
                    ..again.clone()
                };
            }
            None => {
                let index = items.iter().map(|item| item.index + 1).max().unwrap_or(0);
                items.push(ItemReport {
                    index,
                    ..again.clone()
                });
            }
        }
    }

    BatchReport {
        items,
        cancelled: first.cancelled || retry.cancelled,
    }
}

/// `outcome`, the job's last, with a retry's outcome, `retry`, merged in.
pub(super) fn merged(outcome: &Outcome, positions: &[usize], retry: &Outcome) -> Outcome {
    match (outcome, retry) {
        (
            Outcome::Synced { trashed, copied },
            Outcome::Synced {
                trashed: trashed_again,
                copied: copied_again,
            },
        ) => Outcome::Synced {
            trashed: merge_by_item(trashed, trashed_again),
            copied: merge_by_item(copied, copied_again),
        },
        (Outcome::Synced { trashed, copied }, Outcome::Batch { report }) => Outcome::Synced {
            trashed: trashed.clone(),
            copied: merge_by_item(copied, report),
        },
        (Outcome::Batch { report }, _) => match report_of(retry) {
            Some(again) => Outcome::Batch {
                report: merge(report, positions, again),
            },
            None => outcome.clone(),
        },
        _ => outcome.clone(),
    }
}
