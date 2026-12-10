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
        match Location::read(path) {
            Ok(Location::Remote(_)) => return Self::Remote,
            Ok(Location::Local(_)) => {}
            Ok(Location::Archive(_)) | Err(_) => return Self::Unknown,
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

/// The physical disks behind the local `path`, which need not exist yet:
/// the device its filesystem is mounted from, followed through device-mapper
/// and RAID (LUKS, LVM, md) to the disks under it, and from a partition to
/// its disk. A filesystem not on a block device (tmpfs, NFS, FUSE) is named
/// by its mount source instead, and `None` means the mount can't be found.
pub fn disks_of(path: &str) -> Option<Disks> {
    let target = nearest_existing(Path::new(path));
    let source = MountTable::read().ok().flatten()?.source_under(&target)?;

    if !source.starts_with("/dev/") {
        return Some(Disks::Mount(source));
    }

    let name = std::fs::canonicalize(&source).ok().and_then(|real| {
        real.file_name()
            .map(|name| name.to_string_lossy().into_owned())
    });
    Some(match name {
        Some(name) => Disks::Block(whole_disks(Path::new("/sys"), &name)),
        None => Disks::Mount(source),
    })
}

/// What a path's filesystem is stored on: physical disks by name, or the
/// mount source of a filesystem that isn't on a block device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disks {
    Block(Vec<String>),
    Mount(String),
}

/// The whole disks under the block device `name`, as `sys` (sysfs) shows
/// them: a device-mapper or md device's `slaves`, followed down, and a
/// partition's disk.
pub(crate) fn whole_disks(sys: &Path, name: &str) -> Vec<String> {
    fn walk(sys: &Path, name: &str, depth: usize, disks: &mut Vec<String>) {
        let device = sys.join("class/block").join(name);

        if depth < 8 {
            if let Ok(slaves) = std::fs::read_dir(device.join("slaves")) {
                let before = disks.len();
                for slave in slaves.flatten() {
                    walk(sys, &slave.file_name().to_string_lossy(), depth + 1, disks);
                }
                if disks.len() > before {
                    return;
                }
            }
        }

        if device.join("partition").exists() {
            let parent = std::fs::canonicalize(&device).ok().and_then(|real| {
                real.parent()
                    .and_then(Path::file_name)
                    .map(|name| name.to_string_lossy().into_owned())
            });
            if let Some(parent) = parent {
                disks.push(parent);
                return;
            }
        }

        disks.push(name.to_string());
    }

    let mut disks = Vec::new();
    walk(sys, name, 0, &mut disks);
    disks.sort();
    disks.dedup();
    disks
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
