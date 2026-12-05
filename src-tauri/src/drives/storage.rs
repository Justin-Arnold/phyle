//! What kind of storage a path is on, which decides how many workers a file
//! job may run at once: a spinning disk gets one, since parallel I/O makes
//! it seek back and forth; anything not known to be solid-state gets few.

use std::path::{Path, PathBuf};

use crate::location::Location;

use super::mountinfo::MountTable;

/// Kinds of storage, by how much parallel I/O they take well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Medium {
    /// A spinning disk: parallel access thrashes it, so one worker.
    Spinning,
    /// An SSD or NVMe drive: a few workers help.
    Flash,
    /// A remote: latency-bound, so many workers hide the round trips.
    Remote,
    /// Not known: a cautious few workers.
    Unknown,
}

impl Medium {
    /// The medium behind `path`. The path need not exist yet; its nearest
    /// existing ancestor decides.
    pub fn of(path: &str) -> Self {
        if Location::has_remote_scheme(path) {
            return Self::Remote;
        }

        let target = nearest_existing(Path::new(path));

        match MountTable::read()
            .ok()
            .flatten()
            .and_then(|table| table.source_under(&target))
            .as_deref()
            .and_then(is_rotational)
        {
            Some(true) => Self::Spinning,
            Some(false) => Self::Flash,
            None => Self::Unknown,
        }
    }

    /// How many workers a job on this medium runs, capped by `max_override`
    /// when the user set one, and never fewer than one.
    pub fn workers(self, max_override: Option<usize>) -> usize {
        let workers = self.usual_workers();
        max_override.map_or(workers, |max| workers.min(max)).max(1)
    }

    /// Workers for this medium before any cap.
    fn usual_workers(self) -> usize {
        match self {
            Self::Spinning => 1,
            Self::Flash => 4,
            Self::Remote => 8,
            Self::Unknown => 2,
        }
    }
}

/// `path` canonicalized, or its nearest ancestor that exists: a folder not
/// made yet is placed by the folder it will be made in, and a symlinked
/// mount point by where it leads.
fn nearest_existing(path: &Path) -> PathBuf {
    path.ancestors()
        .find_map(|ancestor| std::fs::canonicalize(ancestor).ok())
        .unwrap_or_else(|| path.to_path_buf())
}

/// Whether the device behind a mount source spins. `None` for sources that
/// aren't block devices (tmpfs, nfs, overlay) or that sysfs can't place.
fn is_rotational(source: &str) -> Option<bool> {
    if !source.starts_with("/dev/") {
        return None;
    }

    let real = std::fs::canonicalize(source).ok()?;
    let name = real.file_name()?.to_str()?;

    // Whole disks, device-mapper and loop devices have their own queue.
    if let Some(rotational) =
        rotational_flag(Path::new(&format!("/sys/block/{name}/queue/rotational")))
    {
        return Some(rotational);
    }

    // A partition reads its disk's flag.
    let resolved = std::fs::canonicalize(format!("/sys/class/block/{name}")).ok()?;
    rotational_flag(&resolved.parent()?.join("queue/rotational"))
}

/// A sysfs `rotational` file: `0` is solid, `1` spins.
fn rotational_flag(path: &Path) -> Option<bool> {
    match std::fs::read_to_string(path).ok()?.trim() {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
