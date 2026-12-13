//! The local side of a transfer with a remote: reading what's being
//! uploaded, and writing what's being downloaded.

use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::copier::{StagedReplace, Symlinks};
use crate::error::{Error, ErrorKind, Result};
use crate::paths;
use crate::provider::Stat;

/// What an upload reads at `from`: the item, or with [`Symlinks::Follow`] a
/// link's target. Links can't be kept on a remote, so
/// [`Symlinks::Preserve`] refuses them.
pub fn source(from: &Path, symlinks: Symlinks) -> Result<fs::Metadata> {
    let own = fs::symlink_metadata(from)
        .map_err(|error| Error::io("Unable to read source metadata", from, error))?;

    if own.file_type().is_symlink() {
        if matches!(symlinks, Symlinks::Preserve) {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "Remote volumes do not support preserving symbolic links. Resolve link targets before copying to a remote volume.",
            )
            .at(from.to_string_lossy().into_owned()));
        }

        return fs::metadata(from)
            .map_err(|error| Error::io("Unable to read symlink target metadata", from, error));
    }

    Ok(own)
}

/// Notes that a folder upload has reached the folder `path`, refusing a
/// folder it has already been through (a link back up the tree).
pub fn visit(path: &Path, visited: &mut HashSet<PathBuf>) -> Result<()> {
    let canonical = fs::canonicalize(path)
        .map_err(|error| Error::io("Unable to resolve source directory", path, error))?;

    if visited.insert(canonical) {
        Ok(())
    } else {
        Err(
            Error::new(ErrorKind::Cycle, "Refusing to transfer a directory cycle.")
                .at(path.to_string_lossy().into_owned()),
        )
    }
}

/// Checks a download of `source` can go to `to`: nothing there, or with
/// `overwrite` a file to replace with a file.
pub fn check_target(source: &Stat, to: &Path, overwrite: bool) -> Result<()> {
    let existing = match fs::symlink_metadata(to) {
        Ok(metadata) => Some(metadata),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(Error::io("Unable to read destination metadata", to, error)),
    };

    if !overwrite {
        return if existing.is_some() {
            Err(paths::occupied(to))
        } else {
            Ok(())
        };
    }

    if let Some(existing) = existing {
        if source.is_dir() || existing.is_dir() {
            return Err(paths::wrong_type(to));
        }
    }

    Ok(())
}

/// Deletes the item at `path` after a move uploaded it.
pub fn delete(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| Error::io("Unable to read item before delete", path, error))?;

    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(path)
            .map_err(|error| Error::io("Unable to delete directory", path, error))
    } else {
        fs::remove_file(path).map_err(|error| Error::io("Unable to delete file", path, error))
    }
}

/// Removes what a failed download left at `path`, as far as it can.
pub fn clean_up(path: &Path) {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return;
    };

    let _ = if metadata.is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
}

/// A file being downloaded. With `overwrite` it's written beside the
/// destination and renamed over it on [`Download::finish`]; without, it's
/// created where it goes and fails if something is there. Dropping it
/// unfinished removes the staged copy.
pub struct Download {
    file: Option<File>,
    stage: Option<StagedReplace>,
    destination: PathBuf,
    /// The modified time to give the file once it's written.
    modified: Option<SystemTime>,
}

impl Download {
    pub fn new(destination: &Path, overwrite: bool) -> Result<Self> {
        let stage = if overwrite {
            Some(StagedReplace::new(destination)?)
        } else {
            None
        };
        let path = stage
            .as_ref()
            .map(StagedReplace::path)
            .unwrap_or(destination);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|error| Error::io("Unable to create destination file", destination, error))?;

        Ok(Self {
            file: Some(file),
            stage,
            destination: destination.to_path_buf(),
            modified: None,
        })
    }

    pub fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        self.write_all_with(bytes, |file, bytes| file.write_all(bytes))
    }

    /// [`Download::write_all`] with the write itself supplied, for tests.
    pub(crate) fn write_all_with<W>(&mut self, bytes: &[u8], write: W) -> Result<()>
    where
        W: FnOnce(&mut File, &[u8]) -> std::io::Result<()>,
    {
        let Some(file) = self.file.as_mut() else {
            return Err(closed(&self.destination));
        };
        write(file, bytes).map_err(|error| {
            Error::io("Unable to write destination file", &self.destination, error)
        })
    }

    /// Gives the file the modified time `at` once it's written, unless the
    /// filesystem refuses it.
    pub fn keep_modified(&mut self, at: Option<SystemTime>) {
        self.modified = at;
    }

    /// Flushes the file, gives it its time, syncs a staged one, and puts it
    /// in place.
    pub fn finish(self) -> Result<()> {
        let modified = self.modified;
        self.finish_with(
            move |file, staged, destination| {
                file.flush().map_err(|error| {
                    Error::io("Unable to flush destination file", destination, error)
                })?;

                if let Some(at) = modified {
                    let _ = file.set_modified(at);
                }

                if staged {
                    file.sync_all().map_err(|error| {
                        Error::io("Unable to sync destination file", destination, error)
                    })?;
                }

                Ok(())
            },
            |stage, destination| stage.finish(destination),
        )
    }

    /// [`Download::finish`] with the flush and the commit supplied, for tests.
    pub(crate) fn finish_with<F, C>(mut self, flush: F, commit: C) -> Result<()>
    where
        F: FnOnce(&mut File, bool, &Path) -> Result<()>,
        C: FnOnce(StagedReplace, &Path) -> Result<()>,
    {
        let staged = self.stage.is_some();
        let mut file = self.file.take().ok_or_else(|| closed(&self.destination))?;

        flush(&mut file, staged, &self.destination)?;
        drop(file);

        if let Some(stage) = self.stage.take() {
            commit(stage, &self.destination)?;
        }

        Ok(())
    }
}

fn closed(destination: &Path) -> Error {
    Error::new(
        ErrorKind::Io,
        "The local download destination is already closed.",
    )
    .at(destination.to_string_lossy().into_owned())
}

impl Drop for Download {
    fn drop(&mut self) {
        // Close the file before the stage guard removes it, which Windows
        // needs when a transfer stops early.
        drop(self.file.take());
        drop(self.stage.take());
    }
}
