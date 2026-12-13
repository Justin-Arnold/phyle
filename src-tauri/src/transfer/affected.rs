//! Whether a failed item may have changed anything, so a retry is not known
//! to be safe: judged from snapshots of its local paths taken before it ran.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use super::remote_runner::{RemoteItem, Route};
use super::{BatchItem, Op};
use crate::error::{Error, ErrorKind};
use crate::paths;

/// What a local path holds, without following a symlink.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Shape {
    Plain,
    Folder,
    Link,
}

/// Enough of a local item's metadata to tell whether it changed: its
/// shape, size and modified time, and which inode it is.
///
/// The journal keeps one without its device, whose number can change from
/// one boot to the next for a USB disk, LVM or NFS.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    pub(crate) shape: Shape,
    pub(crate) len: u64,
    pub(crate) mtime_ns: Option<u128>,
    #[serde(skip)]
    pub(crate) device: u64,
    pub(crate) inode: u64,
}

impl Snapshot {
    /// The item at `path`, after `~` is expanded; none when nothing is there
    /// or it can't be read.
    pub(crate) fn take(path: &str) -> Option<Self> {
        let metadata = fs::symlink_metadata(paths::expand(path).ok()?).ok()?;
        let shape = if metadata.file_type().is_symlink() {
            Shape::Link
        } else if metadata.is_dir() {
            Shape::Folder
        } else {
            Shape::Plain
        };

        Some(Self {
            shape,
            len: metadata.len(),
            mtime_ns: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|since| since.as_nanos()),
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }

    /// As the journal keeps it.
    pub(crate) fn stored(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// One the journal kept, whose device isn't known.
    pub(crate) fn from_stored(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }

    /// Whether this and `other` are the same item, changed or not, whatever
    /// their devices say.
    pub(crate) fn same_item(&self, other: &Self) -> bool {
        self.shape == other.shape && self.inode == other.inode
    }

    pub(crate) fn is_folder(&self) -> bool {
        self.shape == Shape::Folder
    }

    /// Whether this and `other` are the same item unchanged, whatever their
    /// devices say.
    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.shape == other.shape
            && self.len == other.len
            && self.mtime_ns == other.mtime_ns
            && self.inode == other.inode
    }
}

/// Whether anything is at local `path`.
pub(super) fn exists(path: &str) -> bool {
    Snapshot::take(path).is_some()
}

/// Whether a folder, not a link to one, is at local `path`.
pub(super) fn is_folder(path: &str) -> bool {
    Snapshot::take(path).is_some_and(|snapshot| snapshot.shape == Shape::Folder)
}

/// Snapshots of an item's local source and destination, taken before it
/// runs.
#[derive(Debug, Default)]
pub(super) struct Before {
    pub(super) source: Option<Snapshot>,
    pub(super) destination: Option<Snapshot>,
}

impl Before {
    pub(super) fn take(item: &BatchItem) -> Self {
        Self {
            source: Snapshot::take(&item.from),
            destination: Snapshot::take(&item.to),
        }
    }

    /// Whether a failed local `op` changed `item`: a copy only through its
    /// destination, a move through either side.
    pub(super) fn changed(&self, op: Op, item: &BatchItem) -> bool {
        let source_changed = || Snapshot::take(&item.from) != self.source;
        let destination_changed = || Snapshot::take(&item.to) != self.destination;

        match op {
            Op::Copy => destination_changed(),
            Op::Move => source_changed() || destination_changed(),
        }
    }
}

/// Whether a failed remote delete may have removed anything: every failure
/// but the first stat of the item may come part way through a tree.
pub(super) fn remote_delete_affected(error: &Error) -> bool {
    error.kind != ErrorKind::RemoteStatFailed
}

impl RemoteItem {
    /// Whether this task, failed with `error`, may have changed anything.
    /// `before` holds snapshots of its local side.
    pub(super) fn affected(&self, error: &Error, op: Op, before: &Before) -> bool {
        match &self.route {
            Route::Down { to, .. } => {
                let after = Snapshot::take(&to.to_string_lossy());

                // A move can finish the local copy and then fail removing the
                // remote source; the snapshot usually shows the copy, but a
                // failed remote delete always counts.
                if op == Op::Move && error.kind == ErrorKind::RemoteDeleteFailed {
                    return true;
                }

                // Nothing there before or after: the local side was cleaned.
                if before.destination.is_none() && after.is_none() {
                    return false;
                }

                // These come before the local destination is written, but a
                // folder's later children can fail the same way, so only an
                // unchanged destination makes them clean.
                let preflight = matches!(
                    error.kind,
                    ErrorKind::RemoteStatFailed | ErrorKind::Exists | ErrorKind::TypeConflict
                );

                !(preflight && after == before.destination)
            }
            // The source is read before anything is uploaded, so a source
            // that was already missing failed before any change.
            Route::Up { .. } => before.source.is_some(),
            // A remote-to-remote copy can fail the same ways part way
            // through a tree, and there's no remote snapshot to compare.
            Route::Across { .. } => true,
        }
    }
}
