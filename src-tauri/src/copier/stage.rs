//! Items that appear only when complete: the hidden sibling an item is
//! written to first, its stage, and the rename that puts it in place.
//!
//! A job's item has a stage named for the job and its place in it,
//! [`stage_name`], so the job can find it again after a quit or crash.
//! Work outside a job gets a fresh random name.

use std::ffi::CString;
use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::backend::local;
use crate::error::{Error, ErrorKind, Result};
use crate::paths;

/// A hidden sibling of a destination that code producing a complete local
/// replacement itself (a remote download, say) writes to, then moves into
/// place with [`StagedReplace::finish`]. Dropping an unfinished stage removes
/// the sibling; after `finish` it no longer exists, so the cleanup is
/// harmless.
pub(crate) struct StagedReplace {
    path: PathBuf,
}

/// The start of the name of every stage of job `job`'s item at `position`:
/// [`stage_name`], and what the sudo helper makes with a random end.
pub fn stage_prefix(job: &str, position: u32) -> String {
    format!(".phyle-{job}-{position}.")
}

/// The name of the stage of job `job`'s item at `position`, beside the
/// item's destination.
pub fn stage_name(job: &str, position: u32) -> String {
    format!("{}tmp", stage_prefix(job, position))
}

/// The start of the name of every stage of the one thing job `job` makes,
/// such as an archive it packs: [`output_stage`], and what the sudo helper
/// names its own.
pub fn output_prefix(job: &str) -> String {
    format!(".phyle-{job}.")
}

/// The name of the stage of the one thing job `job` makes.
pub fn output_stage(job: &str) -> String {
    format!("{}tmp", output_prefix(job))
}

impl StagedReplace {
    pub(crate) fn new(destination: &Path) -> Result<Self> {
        Ok(Self {
            path: sibling(destination, "copy")?,
        })
    }

    /// The stage called `name` beside `destination`, or without a name a
    /// fresh hidden sibling for `operation`. Only the job a name belongs to
    /// makes a stage of that name, so one already there was left by its
    /// earlier run, and is removed.
    pub(crate) fn named(destination: &Path, name: Option<&str>, operation: &str) -> Result<Self> {
        let Some(name) = name else {
            return Ok(Self {
                path: sibling(destination, operation)?,
            });
        };
        let path = destination.with_file_name(name);
        if fs::symlink_metadata(&path).is_ok() {
            local::remove(&path)?;
        }
        Ok(Self { path })
    }

    /// [`StagedReplace::named`] for an item that's a `folder` or not. A
    /// folder's stage that an earlier run left is kept, to carry on in,
    /// which is said; anything else left is removed.
    pub(super) fn continued(
        destination: &Path,
        name: Option<&str>,
        operation: &str,
        folder: bool,
    ) -> Result<(Self, bool)> {
        if let Some(name) = name.filter(|_| folder) {
            let path = destination.with_file_name(name);
            if fs::symlink_metadata(&path).is_ok_and(|left| left.is_dir()) {
                return Ok((Self { path }, true));
            }
        }
        Ok((Self::named(destination, name, operation)?, false))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Puts the stage at `destination`, where nothing may be: an item that
    /// appeared there meanwhile fails it, as [`ErrorKind::Exists`].
    pub(crate) fn place_new(self, destination: &Path) -> Result<()> {
        place_with(
            &self.path,
            destination,
            false,
            "Unable to place copied item",
            rename_no_replace,
        )
    }

    /// Renames the stage over `destination`, which may be anything but a
    /// folder.
    pub(crate) fn finish(self, destination: &Path) -> Result<()> {
        self.finish_using(destination, |staged, to| commit(staged, to, true))
    }

    /// [`StagedReplace::finish`], placing the stage with `rename`.
    pub(super) fn finish_using<R>(self, destination: &Path, rename: R) -> Result<()>
    where
        R: FnOnce(&Path, &Path) -> io::Result<()>,
    {
        place_with(
            &self.path,
            destination,
            true,
            "Unable to replace destination",
            rename,
        )
    }

    /// Flushes a moved item's stage and places it at `destination`.
    pub(super) fn finish_move(self, destination: &Path, overwrite: bool) -> Result<()> {
        place_moved_with(&self.path, destination, overwrite, |staged, to| {
            commit(staged, to, overwrite)
        })
    }

    /// Flushes the stage, so what's placed is on disk before it shows.
    pub(crate) fn flush(&self, reported: &Path) -> Result<()> {
        flush(&self.path, reported)
    }
}

impl Drop for StagedReplace {
    fn drop(&mut self) {
        discard(&self.path);
    }
}

/// A free hidden path beside `to`, named for `operation`. A process-wide
/// sequence keeps names apart when workers read the same clock tick; creating
/// the item there is still the final check against another process.
pub(super) fn sibling(to: &Path, operation: &str) -> Result<PathBuf> {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    let folder = to.parent().unwrap_or_else(|| Path::new("."));
    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);

    for attempt in 0..100 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let candidate = folder.join(format!(
            ".phyle-{operation}-{}-{nanos}-{sequence}-{attempt}.tmp",
            std::process::id(),
        ));

        match fs::symlink_metadata(&candidate) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(candidate),
            Ok(_) => {}
            Err(error) => {
                return Err(Error::io(
                    "Unable to inspect temporary destination",
                    &candidate,
                    error,
                ))
            }
        }
    }

    Err(Error::new(
        ErrorKind::Io,
        format!("Unable to reserve a temporary destination for the {operation}."),
    )
    .at(to.to_string_lossy()))
}

/// Flushes a moved item at `staged` and places it at `to` with `rename`.
pub(super) fn place_moved_with<R>(
    staged: &Path,
    to: &Path,
    overwrite: bool,
    rename: R,
) -> Result<()>
where
    R: FnOnce(&Path, &Path) -> io::Result<()>,
{
    if let Err(error) = flush(staged, to) {
        discard(staged);
        return Err(error);
    }

    place_with(staged, to, overwrite, "Unable to place moved item", rename)
}

/// Places `staged` at `to` with `rename`, failing worded "{action}: …". An
/// existing `to` is refused without `overwrite`, and a folder always is. The
/// stage is removed on failure; on success the folder is synced so the
/// rename survives a power loss where the filesystem allows.
pub(super) fn place_with<R>(
    staged: &Path,
    to: &Path,
    overwrite: bool,
    action: &str,
    rename: R,
) -> Result<()>
where
    R: FnOnce(&Path, &Path) -> io::Result<()>,
{
    // An item that appeared at `to` since the check is refused by the
    // rename itself, and worded as the destination being taken.
    let placed = refuse_taken(to, overwrite).and_then(|()| {
        rename(staged, to).map_err(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                paths::occupied(to)
            } else {
                Error::io(action, to, error)
            }
        })
    });

    if placed.is_ok() {
        sync_folder_of(to);
    } else {
        discard(staged);
    }

    placed
}

fn refuse_taken(to: &Path, overwrite: bool) -> Result<()> {
    if !paths::exists(to)? {
        return Ok(());
    }

    if !overwrite {
        return Err(paths::occupied(to));
    }

    let metadata = fs::symlink_metadata(to)
        .map_err(|error| Error::io("Unable to read destination metadata", to, error))?;

    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        return Err(paths::wrong_type(to));
    }

    Ok(())
}

/// Renames `staged` to `to`. With `overwrite` a file at `to` is replaced
/// atomically; without it the rename fails if anything is there, checked
/// by the rename itself, so nothing that appears meanwhile is clobbered.
pub(super) fn commit(staged: &Path, to: &Path, overwrite: bool) -> io::Result<()> {
    if overwrite {
        return fs::rename(staged, to);
    }

    let staged = c_path(staged, "staged path contains an interior NUL byte")?;
    let to = c_path(to, "destination path contains an interior NUL byte")?;

    // SAFETY: both strings are NUL-terminated and alive for the call.
    let status = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            staged.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    };

    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Renames `from` to `to`, never replacing anything at `to`: the failure is
/// [`io::ErrorKind::AlreadyExists`]. Where the filesystem can't refuse a
/// replace within the rename, it checks first. A rename that only changes
/// the case of a name, on a filesystem that ignores case, goes ahead.
pub(crate) fn rename_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    match commit(from, to, false) {
        Ok(()) => Ok(()),
        Err(error)
            if error.kind() == io::ErrorKind::AlreadyExists && only_case_differs(from, to) =>
        {
            fs::rename(from, to)
        }
        Err(error) if matches!(error.raw_os_error(), Some(libc::EINVAL | libc::ENOSYS)) => {
            if fs::symlink_metadata(to).is_ok() {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            fs::rename(from, to)
        }
        Err(error) => Err(error),
    }
}

/// Whether `from` and `to` are one item whose names differ only in case:
/// the same folder, names equal ignoring case, and the same file on disk.
fn only_case_differs(from: &Path, to: &Path) -> bool {
    let same_folder = from.parent() == to.parent();
    let same_name = match (from.file_name(), to.file_name()) {
        (Some(from), Some(to)) => {
            from != to
                && from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase()
        }
        _ => false,
    };
    let same_item = match (fs::symlink_metadata(from), fs::symlink_metadata(to)) {
        (Ok(from), Ok(to)) => {
            use std::os::unix::fs::MetadataExt;
            from.dev() == to.dev() && from.ino() == to.ino()
        }
        _ => false,
    };

    same_folder && same_name && same_item
}

fn c_path(path: &Path, refusal: &'static str) -> io::Result<CString> {
    CString::new(path.as_os_str().as_bytes())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, refusal))
}

/// Flushes a staged item to disk: a file itself, a folder by syncing its
/// whole filesystem, once, rather than each file in it. A link needs
/// nothing.
fn flush(staged: &Path, reported: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(staged)
        .map_err(|error| Error::io("Unable to read staged item", reported, error))?;

    if metadata.is_file() {
        File::open(staged)
            .and_then(|file| file.sync_all())
            .map_err(|error| Error::io("Unable to flush staged item", reported, error))?;
    } else if metadata.is_dir() {
        let folder = File::open(staged)
            .map_err(|error| Error::io("Unable to flush staged item", reported, error))?;
        // SAFETY: the descriptor is open for the call.
        if unsafe { libc::syncfs(std::os::fd::AsRawFd::as_raw_fd(&folder)) } != 0 {
            return Err(Error::io(
                "Unable to flush staged item",
                reported,
                io::Error::last_os_error(),
            ));
        }
    }

    Ok(())
}

/// `error` naming `to` where it named a path inside `stage`, which the
/// user never sees.
pub(crate) fn unstaged(mut error: Error, stage: &Path, to: &Path) -> Error {
    if let Some(path) = &error.path {
        if let Ok(rest) = Path::new(path).strip_prefix(stage) {
            let shown = if rest.as_os_str().is_empty() {
                to.to_path_buf()
            } else {
                to.join(rest)
            };
            error.path = Some(shown.to_string_lossy().into_owned());
        }
    }
    error
}

/// Syncs the folder `path` is in, when the filesystem allows. The item is in
/// place by then and can't be rolled back, so a failure is ignored.
fn sync_folder_of(path: &Path) {
    let folder = path.parent().unwrap_or_else(|| Path::new("."));

    if let Ok(folder) = File::open(folder) {
        let _ = folder.sync_all();
    }
}

/// Removes whatever a failed copy left at `path`, if anything.
pub(super) fn discard(path: &Path) {
    let _ = local::remove(path);
}

/// Whether a rename failed because the two paths are on different devices.
pub(super) fn crosses_devices(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::EXDEV)
}
