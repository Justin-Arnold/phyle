//! Single-item operations as root: listing, details, creating, chmod and
//! delete, and the copy, move and rename entry points.

use std::path::Path;

use super::parse::{self, Stat, LIST_FORMAT, STAT_FORMAT};
use super::runner::Call;
use super::script::Carry;
use super::Sudo;
use crate::backend::local::Mode;
use crate::backend::sort_listing;
use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails, EntryKind};
use crate::paths;

/// Creates an empty file at `$1`, failing when anything is already there.
/// The path is an argument, never part of the script.
const CREATE_FILE: &str = "if [ -e \"$1\" ]; then exit 1; fi; : > \"$1\"";

/// A recursive chmod of `$1`: folders below it take `$3`, files below it
/// `$2`, and the item itself `$2` last, so a mode without search on a folder
/// can't block the descent.
const CHMOD_TREE: &str = "find \"$1\" -mindepth 1 -type d -exec chmod \"$3\" {} +; \
                          find \"$1\" -mindepth 1 -type f -exec chmod \"$2\" {} +; \
                          chmod \"$2\" \"$1\"";

impl Sudo {
    pub fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let folder = paths::expand(path)?;
        let call = Call::new("find")
            .arg(&folder)
            .args(["-mindepth", "1", "-maxdepth", "1", "-printf", LIST_FORMAT])
            .about(&folder);
        let mut entries = parse::listing(&self.exec(&call)?)?;

        sort_listing(&mut entries);
        Ok(entries)
    }

    /// Everything known about one item; a symlink is described by its target
    /// when that can be read.
    pub fn details(&self, path: &str) -> Result<EntryDetails> {
        let path = paths::expand(path)?;
        let own = self.stat(&path, false)?;
        let is_symlink = own.kind == EntryKind::Symlink;
        let shown = if is_symlink {
            self.stat(&path, true).unwrap_or(own)
        } else {
            own
        };

        Ok(shown.details(&path, is_symlink))
    }

    pub fn create_folder(&self, path: &str) -> Result<()> {
        let path = paths::expand(path)?;
        self.exec(&Call::new("mkdir").arg(&path).about(&path))
            .map(drop)
    }

    /// Creates an empty file, refusing to touch anything already there.
    pub fn create_file(&self, path: &str) -> Result<()> {
        let path = paths::expand(path)?;
        let call = Call::new("sh")
            .args(["-c", CREATE_FILE, "sh"])
            .arg(&path)
            .about(&path);

        self.exec(&call).map(drop)
    }

    /// Sets `mode` on `path`. With `recursive`, files below it take `mode`
    /// and folders take it with search added wherever read is set.
    pub fn chmod(&self, path: &str, mode: u32, recursive: bool) -> Result<()> {
        let path = paths::expand(path)?;
        let mode = mode & 0o7777;
        let call = if recursive {
            Call::new("sh")
                .args(["-c", CHMOD_TREE, "sh"])
                .arg(&path)
                .arg(format!("{mode:o}"))
                .arg(format!("{:o}", Mode(mode).searchable()))
        } else {
            Call::new("chmod").arg(format!("{mode:o}")).arg(&path)
        };

        self.exec(&call.about(&path)).map(drop)
    }

    /// Renames `from` to `to`: a move that refuses when anything is already
    /// at `to`.
    pub fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.carry(Carry::Move, from, to, false, None)
    }

    /// Deletes `path` and everything in it, stopping at a cancel. The root
    /// folder is refused.
    pub fn delete(&self, path: &str) -> Result<()> {
        let path = paths::expand(path)?;

        if path.as_os_str().is_empty() || path == Path::new("/") {
            return Err(Error::new(
                ErrorKind::InvalidPath,
                "Refusing to delete the root directory.",
            )
            .at(path.to_string_lossy()));
        }

        self.exec_watched(
            &Call::watched("rm")
                .args(["-rf", "--"])
                .arg(&path)
                .about(&path),
        )
        .map(drop)
    }

    pub fn copy(&self, from: &str, to: &str, overwrite: bool) -> Result<()> {
        self.carry(Carry::Copy, from, to, overwrite, None)
    }

    pub fn move_to(&self, from: &str, to: &str, overwrite: bool) -> Result<()> {
        self.carry(Carry::Move, from, to, overwrite, None)
    }

    /// [`Sudo::copy`] for a job's item: its stage's name starts with
    /// `stage`, from [`crate::copier::stage_prefix`], so the job can find it.
    pub fn copy_staged(
        &self,
        from: &str,
        to: &str,
        overwrite: bool,
        stage: Option<&str>,
    ) -> Result<()> {
        self.carry(Carry::Copy, from, to, overwrite, stage)
    }

    /// [`Sudo::move_to`] for a job's item, named as [`Sudo::copy_staged`].
    pub fn move_staged(
        &self,
        from: &str,
        to: &str,
        overwrite: bool,
        stage: Option<&str>,
    ) -> Result<()> {
        self.carry(Carry::Move, from, to, overwrite, stage)
    }

    /// What `stat` says of `path`, following a symlink when `follow` is on.
    fn stat(&self, path: &Path, follow: bool) -> Result<Stat> {
        let call = Call::new("stat")
            .args(follow.then_some("-L"))
            .args(["-c", STAT_FORMAT, "--"])
            .arg(path)
            .about(path);

        Stat::parse(&self.exec(&call)?)
    }

    /// Whether anything, a dangling symlink included, is at `path`.
    pub(super) fn exists(&self, path: &Path) -> Result<bool> {
        Ok(self.test("-e", path)? || self.test("-L", path)?)
    }

    pub(super) fn is_folder(&self, path: &Path) -> Result<bool> {
        self.test("-d", path)
    }

    fn test(&self, flag: &str, path: &Path) -> Result<bool> {
        self.holds(&Call::new("test").arg(flag).arg(path).about(path))
    }
}
