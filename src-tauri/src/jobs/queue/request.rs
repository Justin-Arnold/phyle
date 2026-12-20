//! What the UI asks a job to do.

use std::collections::HashSet;

use serde::Deserialize;

use crate::archive::PackOptions;
use crate::remote::RemoteRef;
use crate::transfer::{BatchItem, Disposal};

/// A job to start: what it does, and how the jobs list names it.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JobStart {
    pub request: JobRequest,
    /// A short description for the jobs list, such as "Copying 3 items".
    pub label: String,
    /// More about the job, such as where it copies to.
    #[serde(default)]
    pub detail: String,
    /// Starts at once rather than waiting its turn: for undo and redo, which
    /// the user is waiting on.
    #[serde(default)]
    pub immediate: bool,
}

/// What a job does.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum JobRequest {
    Cleanup(crate::disk::cleanup::Cleanup),
    Copy(Transfer),
    Move(Transfer),
    Delete(Delete),
    /// Puts items back from the Trash.
    Restore(Restore),
    /// Trashes what a folder comparison removes, then copies what it adds.
    Sync(FolderSync),
    Archive(Archive),
    Extract(Extract),
    /// Renames items in one folder, as one: a failure or cancel puts every
    /// renamed item back.
    Rename(Rename),
    /// Measures what items take up. It only reads, so it never waits.
    Measure(Measure),
}

/// Items to copy or move.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Transfer {
    pub items: Vec<BatchItem>,
    /// At most this many items or files at once, when the user set it.
    #[serde(default)]
    pub max_concurrency: Option<u32>,
}

/// Items to delete. Whether they go to the Trash or for good is always
/// said: a request without it is refused, never deleted for good.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Delete {
    pub paths: Vec<String>,
    pub disposal: Disposal,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Restore {
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FolderSync {
    /// Paths to move to the Trash first.
    pub trash: Vec<String>,
    /// Then the items to copy. One whose destination was among `trash` and
    /// stayed there isn't copied.
    pub items: Vec<BatchItem>,
    #[serde(default)]
    pub max_concurrency: Option<u32>,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Archive {
    pub paths: Vec<String>,
    pub destination: String,
    #[serde(default)]
    pub options: Option<PackOptions>,
    #[serde(default)]
    pub overwrite: bool,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Extract {
    pub paths: Vec<String>,
    pub destination_directory: String,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Rename {
    /// The renames, in order: each item to a temporary name, then each to
    /// its new name.
    pub steps: Vec<RenameStep>,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Measure {
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RenameStep {
    pub from: String,
    pub to: String,
    /// The item as it was named before the job, for reports.
    pub item: String,
}

impl Rename {
    /// Where each item ends up, in the order the steps first touch them:
    /// its name before the job, and the name its last step gives it. An
    /// item that ends where it started isn't listed.
    pub fn moves(&self) -> Vec<(String, String)> {
        let mut order: Vec<&str> = Vec::new();
        let mut last: std::collections::HashMap<&str, &str> = std::collections::HashMap::new();
        for step in &self.steps {
            if last.insert(&step.item, &step.to).is_none() {
                order.push(&step.item);
            }
        }
        order
            .into_iter()
            .filter_map(|item| {
                let to = last[item];
                (item != to).then(|| (item.to_string(), to.to_string()))
            })
            .collect()
    }
}

impl JobRequest {
    pub fn kind(&self) -> JobKind {
        match self {
            Self::Cleanup(c) if c.destination.is_some() => JobKind::Move,
            Self::Cleanup(_) => JobKind::Delete,
            Self::Copy(_) => JobKind::Copy,
            Self::Move(_) => JobKind::Move,
            Self::Delete(_) => JobKind::Delete,
            Self::Restore(_) => JobKind::Restore,
            Self::Sync(_) => JobKind::Sync,
            Self::Archive(_) => JobKind::Archive,
            Self::Extract(_) => JobKind::Extract,
            Self::Rename(_) => JobKind::Rename,
            Self::Measure(_) => JobKind::Measure,
        }
    }

    /// Every path the job reads or writes, as the UI wrote them: what
    /// decides whose turn it waits for. A measure only reads, and has none.
    pub fn paths(&self) -> Vec<String> {
        let items = |items: &[BatchItem]| {
            items
                .iter()
                .flat_map(|item| [item.from.clone(), item.to.clone()])
                .collect::<Vec<_>>()
        };

        match self {
            Self::Copy(transfer) | Self::Move(transfer) => items(&transfer.items),
            Self::Delete(delete) => delete.paths.clone(),
            Self::Cleanup(c) => c
                .items
                .iter()
                .chain(c.destination.iter())
                .map(|p| p.path.clone())
                .chain(
                    c.items
                        .iter()
                        .filter_map(|p| p.keep.as_ref().map(|keep| keep.path.clone())),
                )
                .collect(),
            Self::Restore(restore) => restore.paths.clone(),
            Self::Sync(sync) => {
                let mut paths = sync.trash.clone();
                paths.extend(items(&sync.items));
                paths
            }
            Self::Archive(archive) => {
                let mut paths = archive.paths.clone();
                paths.push(archive.destination.clone());
                paths
            }
            Self::Extract(extract) => {
                let mut paths = extract.paths.clone();
                paths.push(extract.destination_directory.clone());
                paths
            }
            Self::Rename(rename) => rename
                .steps
                .iter()
                .flat_map(|step| [step.from.clone(), step.to.clone()])
                .collect(),
            Self::Measure(_) => Vec::new(),
        }
    }

    /// The remotes the job works on, Measure's included, which keeps its
    /// paths out of [`JobRequest::paths`] so it never waits its turn.
    pub fn remote_ids(&self) -> HashSet<String> {
        let measured = match self {
            Self::Measure(measure) => measure.paths.clone(),
            _ => Vec::new(),
        };
        self.paths()
            .iter()
            .chain(&measured)
            .filter_map(|path| RemoteRef::parse(path))
            .map(|remote| remote.remote)
            .collect()
    }

    /// How many items the job was given.
    #[allow(clippy::len_without_is_empty)]
    pub fn len(&self) -> usize {
        match self {
            Self::Copy(transfer) | Self::Move(transfer) => transfer.items.len(),
            Self::Delete(delete) => delete.paths.len(),
            Self::Cleanup(c) => c.items.len(),
            Self::Restore(restore) => restore.paths.len(),
            Self::Sync(sync) => sync.trash.len() + sync.items.len(),
            Self::Archive(archive) => archive.paths.len(),
            Self::Extract(extract) => extract.paths.len(),
            Self::Rename(rename) => rename.steps.len(),
            Self::Measure(measure) => measure.paths.len(),
        }
    }
}

/// The kinds of job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum JobKind {
    Copy,
    Move,
    Delete,
    Restore,
    Sync,
    Archive,
    Extract,
    Rename,
    Measure,
}

impl JobKind {
    /// The word the job's id starts with, and its progress is reported as.
    pub fn word(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
            Self::Delete => "delete",
            Self::Restore => "restore",
            Self::Sync => "sync",
            Self::Archive => "archive",
            Self::Extract => "extract",
            Self::Rename => "rename",
            Self::Measure => "measure",
        }
    }
}
