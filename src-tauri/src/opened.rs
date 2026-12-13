//! Copies made to open, preview or check a file that isn't a local file: a
//! remote file downloaded, an archive entry extracted. Each running Phyle
//! keeps its copies under `<temp>/phyle-<kind>/<pid>-<start>/`, `<start>`
//! being when the process started, so the folder of a Phyle that has gone
//! is known for what it is and removed at the next start.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Error, Result};
use crate::paths;

/// What a copy was made from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Remote,
    Archive,
}

impl Kind {
    const ALL: [Self; 2] = [Self::Remote, Self::Archive];

    /// The folder under the temporary folder that holds this kind's copies.
    fn folder(self) -> &'static str {
        match self {
            Self::Remote => "phyle-remote-open",
            Self::Archive => "phyle-archive-open",
        }
    }
}

/// A new, empty folder for one copy, inside this Phyle's own folder for
/// `kind`.
pub fn new_folder(kind: Kind) -> Result<PathBuf> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let folder =
        own_folder(&std::env::temp_dir(), kind).join(format!("{nanos}-{}", paths::nonce(6)));
    fs::create_dir_all(&folder)
        .map_err(|error| Error::io("Unable to make a folder for a copy", &folder, error))?;
    Ok(folder)
}

/// Removes the folder holding `copy` when it's one of this Phyle's copies;
/// anything else is left alone.
pub fn discard(copy: &Path) {
    discard_in(&std::env::temp_dir(), copy);
}

/// Removes the copies of every Phyle that has gone. Run once, at start.
pub fn sweep() {
    sweep_in(&std::env::temp_dir(), started);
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
    let ours = Kind::ALL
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
    for kind in Kind::ALL {
        let Ok(entries) = fs::read_dir(temp.join(kind.folder())) else {
            continue;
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
            if gone {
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
