//! Staging an extracted file: it is written to a hidden file beside its
//! destination, then moved into place in one step, which replaces what is
//! there only when asked to.

use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Error, ErrorKind, Result};

/// How a staged file's name starts.
const PREFIX: &str = ".phyle-extract-";

/// How many names a stage tries before giving up.
const ATTEMPTS: u32 = 100;

/// A hidden file beside a destination that an extracted file is written to.
/// Dropping it before it is committed removes it.
pub(super) struct Stage {
    path: PathBuf,
    committed: bool,
}

impl Stage {
    /// Creates the hidden file beside `destination`, under a name no other
    /// stage of this process can pick.
    pub(super) fn create(destination: &Path) -> Result<(Self, File)> {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);

        let parent = destination.parent().unwrap_or_else(|| Path::new("."));
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);

        for attempt in 0..ATTEMPTS {
            let path = parent.join(format!(
                "{PREFIX}{}-{}-{sequence}-{attempt}.tmp",
                std::process::id(),
                clock_nanos()
            ));

            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    let stage = Self {
                        path,
                        committed: false,
                    };
                    return Ok((stage, file));
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => {
                    return Err(Error::io(
                        "Unable to create temporary extracted file",
                        destination,
                        error,
                    ));
                }
            }
        }

        Err(Error::new(
            ErrorKind::Io,
            "Unable to allocate a temporary path for the extracted file.",
        )
        .at(destination.to_string_lossy().into_owned()))
    }

    /// Moves the staged file to `destination`. Without `overwrite`, an item
    /// already there, even one that appeared a moment ago, is left alone.
    pub(super) fn commit(mut self, destination: &Path, overwrite: bool) -> Result<()> {
        let moved = if overwrite {
            fs::rename(&self.path, destination)
        } else {
            rename_no_clobber(&self.path, destination)
        };

        match moved {
            Ok(()) => {
                self.committed = true;
                sync_parent(destination);
                Ok(())
            }
            Err(error) if !overwrite && error.kind() == io::ErrorKind::AlreadyExists => {
                Err(Error::new(
                    ErrorKind::Exists,
                    "An item already exists at the destination.",
                )
                .at(destination.to_string_lossy().into_owned()))
            }
            Err(error) => Err(Error::io(
                "Unable to place extracted file",
                destination,
                error,
            )),
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Nanoseconds since the Unix epoch, for names that should not repeat.
pub(super) fn clock_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
}

/// Renames `from` to `to` unless `to` exists, as one step.
fn rename_no_clobber(from: &Path, to: &Path) -> io::Result<()> {
    let c_path = |path: &Path, what: &str| {
        CString::new(path.as_os_str().as_bytes()).map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{what} path contains an interior NUL byte"),
            )
        })
    };
    let from = c_path(from, "staged")?;
    let to = c_path(to, "destination")?;

    // SAFETY: both C strings are NUL-terminated and live through the call.
    // RENAME_NOREPLACE makes the existence check and the rename one step.
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };

    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Syncs the folder holding `path`, so a rename into it lasts; a folder that
/// can't be synced is let be.
fn sync_parent(path: &Path) {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));

    if let Ok(folder) = File::open(parent) {
        let _ = folder.sync_all();
    }
}
