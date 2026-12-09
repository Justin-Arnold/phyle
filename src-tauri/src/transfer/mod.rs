//! Batch copy, move, delete and restore, and single-item changes, across
//! local folders, archives and remotes. Local work goes to [`crate::copier`]
//! or through sudo; remote work goes to [`crate::remote`].
//!
//! - `entries`: listing, details, creating, chmod and rename of one item.
//! - `copy_move`: sorting a batch by where it goes, and running it.
//! - `delete`: deleting, to the Trash or for good, and restoring.
//! - `local_runner` and `remote_runner`: running local and remote items.
//! - `affected`: whether a failed item may have changed anything.
//! - `report`: each item's outcome, and the batch report they make.

mod affected;
mod copy_move;
mod delete;
mod entries;
mod local_runner;
mod remote_runner;
mod report;
#[cfg(test)]
mod tests;

use serde::Deserialize;

use crate::copier::{CopyItem, Symlinks};
use crate::location::Location;

pub use copy_move::{copy, relocate};
pub use delete::{delete, restore};
pub use entries::{chmod, create_file, create_folder, details, list, rename, same_device};

/// One item of a copy or move batch, as the UI sends it.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BatchItem {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub overwrite: bool,
    #[serde(default)]
    pub symlink_mode: Symlinks,
}

impl From<&BatchItem> for CopyItem {
    fn from(item: &BatchItem) -> Self {
        Self {
            from: item.from.clone(),
            to: item.to.clone(),
            overwrite: item.overwrite,
            symlinks: item.symlink_mode,
        }
    }
}

/// Where a delete sends local items.
#[derive(Debug, Clone, Copy, Default, Deserialize, Eq, PartialEq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Disposal {
    #[default]
    Permanent,
    Trash,
}

/// What a copy or move batch does with each item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Op {
    Copy,
    Move,
}

impl Op {
    /// The operation progress events name.
    fn name(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "move",
        }
    }
}

/// A batch item with its place in the batch.
#[derive(Debug, Clone)]
struct Queued {
    index: usize,
    item: BatchItem,
}

/// The side of `from` and `to` inside an archive, `from` first: the path an
/// archive's read-only error names.
fn archive_side<'a>(from: &'a str, to: &'a str) -> Option<&'a str> {
    [from, to]
        .into_iter()
        .find(|path| Location::is_archive(path))
}
