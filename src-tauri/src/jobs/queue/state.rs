//! What the UI sees of a job: its state, progress, and how it ended.

use serde::Serialize;

use super::request::JobKind;
use crate::desktop::size::Sizes;
use crate::error::Error;
use crate::model::{BatchReport, ItemStatus, Progress};
use crate::transfer;

/// Where a job is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum JobStatus {
    /// Waiting its turn on a disk or server another job is using.
    Queued,
    Running,
    /// Asked to pause; its work hasn't reached a point it can stop at yet.
    Pausing,
    Paused,
    /// Asked to cancel; its work is stopping and cleaning up.
    Cancelling,
    Completed,
    Failed,
    Cancelled,
    /// Cut short when Phyle last quit or crashed. It may resume.
    Interrupted,
}

impl JobStatus {
    /// Its name, as the journal keeps it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Pausing => "pausing",
            Self::Paused => "paused",
            Self::Cancelling => "cancelling",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    pub fn is_finished(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::Interrupted
        )
    }

    /// Whether a job in this status keeps its disks and servers to itself.
    pub(super) fn holds_places(self) -> bool {
        matches!(self, Self::Running | Self::Pausing | Self::Cancelling)
    }
}

/// What a running job is doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    /// Counting what it will do, so its totals stay put.
    Counting,
    #[default]
    Working,
}

/// A job as the UI shows it.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JobState {
    pub id: String,
    pub kind: JobKind,
    pub label: String,
    pub detail: String,
    pub status: JobStatus,
    pub phase: Phase,
    pub progress: Progress,
    /// How many items failed, once it finished.
    pub failures: usize,
    /// Why it failed, when it failed as a whole rather than item by item.
    pub error: Option<Error>,
    /// How it ended. Only the event that finishes the job carries it.
    pub outcome: Option<Outcome>,
    /// Milliseconds since the Unix epoch.
    pub created_at: u64,
    pub finished_at: Option<u64>,
    /// The items that didn't complete, and why, once it finished.
    pub failed: Vec<FailedItem>,
    /// Whether Retry would run some of its items again.
    pub can_retry: bool,
    /// Whether some items were denied access and could be run again as
    /// root: all on this computer, and left untouched.
    pub can_retry_as_root: bool,
    /// Whether Resume would carry on with a job a quit or crash cut short.
    pub can_resume: bool,
    /// Whether it runs as root, so resuming it asks for the password again.
    pub as_root: bool,
}

/// An item that didn't complete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FailedItem {
    pub path: String,
    pub reason: String,
}

/// What a finished job did.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Outcome {
    /// A copy, move, delete or restore, item by item.
    Batch {
        report: BatchReport,
    },
    /// A sync: what it moved to the Trash, then what it copied.
    Synced {
        trashed: BatchReport,
        copied: BatchReport,
    },
    /// An archive was made.
    Packed,
    /// What extracting made, at the top of the destination.
    Extracted {
        paths: Vec<String>,
    },
    Renamed {
        renamed: Renamed,
    },
    Measured {
        sizes: Sizes,
    },
}

/// How a batch rename ended. When it stops early, it puts back what it
/// renamed, newest first.
#[derive(Debug, Clone, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Renamed {
    pub cancelled: bool,
    /// The rename that failed, which stopped it.
    pub failure: Option<RenameFailure>,
    /// The rename back that failed, which left items under other names.
    pub stuck: Option<StuckRename>,
}

impl Renamed {
    /// What went wrong, in a line: the rename that failed, and the rename
    /// back that left items under other names.
    fn problem(&self) -> Option<Error> {
        let failure = self.failure.as_ref();
        let Some(stuck) = &self.stuck else {
            return failure.map(|failure| {
                Error::new(
                    failure.reason.kind,
                    format!(
                        "Couldn’t rename “{}”, so nothing was renamed: {}",
                        name_of(&failure.item),
                        failure.reason.message
                    ),
                )
                .at(failure.item.clone())
            });
        };

        let what = match failure {
            Some(failure) => format!("Couldn’t rename “{}”", name_of(&failure.item)),
            None => "Cancelled".to_string(),
        };
        let because = failure.map_or_else(String::new, |failure| {
            format!(" ({})", failure.reason.message.trim_end_matches('.'))
        });
        Some(
            Error::new(
                stuck.reason.kind,
                format!(
                    "{what}{because}, and couldn’t put “{}” back: {}",
                    name_of(&stuck.item),
                    stuck.reason.message
                ),
            )
            .at(stuck.item.clone()),
        )
    }
}

/// The last part of a path or URI.
fn name_of(path: &str) -> &str {
    let trimmed = path.trim_end_matches('/');
    trimmed.rsplit('/').next().unwrap_or(trimmed)
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RenameFailure {
    /// The item, by the name it had before the job.
    pub item: String,
    pub reason: Error,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StuckRename {
    pub item: String,
    pub reason: Error,
    /// Each item not put back, and where it was left.
    pub left: Vec<LeftItem>,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LeftItem {
    pub item: String,
    pub at: String,
}

impl Outcome {
    /// How many items failed.
    pub fn failures(&self) -> usize {
        match self {
            Self::Batch { report } => report.failed_count(),
            Self::Synced { trashed, copied } => trashed.failed_count() + copied.failed_count(),
            Self::Renamed { renamed } => {
                usize::from(renamed.failure.is_some())
                    + renamed.stuck.as_ref().map_or(0, |stuck| stuck.left.len())
            }
            Self::Packed | Self::Extracted { .. } | Self::Measured { .. } => 0,
        }
    }

    /// The items that didn't complete, and why.
    pub fn failed_items(&self) -> Vec<FailedItem> {
        let of_report = |report: &BatchReport| {
            report
                .items
                .iter()
                .filter(|item| matches!(item.status, ItemStatus::Failed | ItemStatus::Partial))
                .map(|item| FailedItem {
                    path: item.from.clone(),
                    reason: item.errors.first().map_or_else(
                        || "It could not be completed.".to_string(),
                        |error| error.message.clone(),
                    ),
                })
                .collect::<Vec<_>>()
        };

        match self {
            Self::Batch { report } => of_report(report),
            Self::Synced { trashed, copied } => {
                let mut failed = of_report(trashed);
                failed.extend(of_report(copied));
                failed
            }
            Self::Renamed { renamed } => {
                let mut failed = renamed
                    .failure
                    .iter()
                    .map(|failure| FailedItem {
                        path: failure.item.clone(),
                        reason: failure.reason.message.clone(),
                    })
                    .collect::<Vec<_>>();
                for left in renamed.stuck.iter().flat_map(|stuck| &stuck.left) {
                    if !failed.iter().any(|item| item.path == left.at) {
                        failed.push(FailedItem {
                            path: left.at.clone(),
                            reason: format!("Left as “{}”", name_of(&left.at)),
                        });
                    }
                }
                failed
            }
            Self::Packed | Self::Extracted { .. } | Self::Measured { .. } => Vec::new(),
        }
    }

    /// What went wrong, as one error, when items failed.
    pub fn problem(&self) -> Option<Error> {
        match self {
            Self::Batch { report } => transfer::problem(&report.items),
            Self::Synced { trashed, copied } => {
                transfer::problem(trashed.items.iter().chain(&copied.items))
            }
            Self::Renamed { renamed } => renamed.problem(),
            Self::Packed | Self::Extracted { .. } | Self::Measured { .. } => None,
        }
    }

    /// Whether the job stopped at a cancel.
    pub fn was_cancelled(&self) -> bool {
        match self {
            Self::Batch { report } => report.cancelled,
            Self::Synced { trashed, copied } => trashed.cancelled || copied.cancelled,
            Self::Renamed { renamed } => renamed.cancelled,
            Self::Packed | Self::Extracted { .. } | Self::Measured { .. } => false,
        }
    }
}
