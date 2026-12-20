//! Private copies of remote files, archive entries and temporary workspaces.
//! Each process has its own `<pid>-<start>` folder under each kind, so the
//! next start can identify copies left behind by a process that has gone.

mod storage;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::error::{Error, Result};
use crate::paths;

/// What a copy was made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Remote,
    Archive,
    Workspace,
}

impl Kind {
    const COPIES: [Self; 2] = [Self::Remote, Self::Archive];

    /// The folder under the temporary folder that holds this kind's copies.
    fn folder(self) -> &'static str {
        match self {
            Self::Remote => "phyle-remote-open",
            Self::Archive => "phyle-archive-open",
            Self::Workspace => "workspaces",
        }
    }
}

/// A new, empty folder for one copy, inside this Phyle's own folder for
/// `kind`.
pub fn new_folder(kind: Kind, size: Option<u64>) -> Result<PathBuf> {
    let root = storage::root(size)?;
    storage::ensure(&root.join(kind.folder()))?;
    let own = own_folder(&root, kind);
    storage::ensure(&own)?;
    let folder = own.join(paths::nonce(16));
    storage::mkdir(&folder)?;
    Ok(folder)
}

/// Before handing a temporary file to another app, remove any permissions
/// it inherited from an archive or the normal download defaults.
pub fn private_file(path: &Path) -> Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|error| Error::io("Unable to make the temporary copy private", path, error))
}

/// Phyle removes these copies on cleanup. Their paths cannot be durable favourites.
pub fn is_temporary_copy(path: &Path) -> bool {
    storage::roots().any(|root| {
        Kind::COPIES
            .iter()
            .any(|kind| path.starts_with(root.join(kind.folder())))
    })
}

/// Removes the folder holding `copy` when it's one of this Phyle's copies;
/// anything else is left alone.
pub fn discard(copy: &Path) {
    for root in storage::roots() {
        discard_in(&root, copy);
    }
}

/// Removes the copies of every Phyle that has gone. Run once, at start.
pub fn sweep() {
    for root in storage::roots() {
        sweep_in(&root, started);
    }
    // Older releases kept opened copies directly in the system temp folder.
    if crate::identity::DISK {
        return;
    }
    for kind in Kind::COPIES {
        sweep_kind(&std::env::temp_dir().join(kind.folder()), started);
    }
}

/// This Phyle's folder for `kind` under `temp`.
fn own_folder(temp: &Path, kind: Kind) -> PathBuf {
    static OWN: OnceLock<String> = OnceLock::new();
    let own = OWN.get_or_init(|| {
        let pid = std::process::id();
        format!("{pid}-{}", started(pid).unwrap_or(0))
    });
    temp.join(kind.folder()).join(own)
}

fn discard_in(temp: &Path, copy: &Path) {
    let Some(folder) = copy.parent() else {
        return;
    };
    // A workspace can hold several files that are still being edited.
    let ours = Kind::COPIES
        .iter()
        .any(|kind| folder.parent() == Some(own_folder(temp, *kind).as_path()));
    if ours {
        if let Err(error) = fs::remove_dir_all(folder) {
            eprintln!(
                "phyle: couldn't remove the copy {}: {error}",
                folder.display()
            );
        }
    }
}

/// Removes each `<pid>-<start>` folder under `temp` whose process isn't
/// running, or is a later one with the same pid. `started` gives a running
/// process's start. A folder named `<pid>-<nanos>`, as copies were kept
/// before, is removed once its pid isn't running. Other names are left.
fn sweep_in(temp: &Path, started: impl Fn(u32) -> Option<u64>) {
    for kind in Kind::COPIES.into_iter().chain([Kind::Workspace]) {
        sweep_kind(&temp.join(kind.folder()), &started);
    }
}

fn sweep_kind(folder: &Path, started: impl Fn(u32) -> Option<u64>) {
    if !storage::safe_to_sweep(folder) {
        return;
    }
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some((pid, start)) = name.to_str().and_then(parse) else {
            continue;
        };
        let running = started(pid);
        // A start in clock ticks since boot is far below a time in
        // nanoseconds since 1970.
        let gone = if start > 1 << 50 {
            running.is_none()
        } else {
            running != Some(start)
        };
        if gone && storage::safe_to_sweep(&entry.path()) {
            let path = entry.path();
            if let Err(error) = fs::remove_dir_all(&path) {
                eprintln!(
                    "phyle: couldn't remove old copies in {}: {error}",
                    path.display()
                );
            }
        }
    }
}

/// `<pid>-<number>`.
fn parse(name: &str) -> Option<(u32, u64)> {
    let (pid, start) = name.split_once('-')?;
    Some((pid.parse().ok()?, start.parse().ok()?))
}

/// When the process `pid` started, in clock ticks since boot, or `None` when
/// it isn't running.
fn started(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name in brackets may hold spaces; field 22, the start, is the 20th
    // after it.
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests;
