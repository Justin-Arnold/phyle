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

/// A recursive chmod of `$1`: folders below it take `$2`, files below it
/// with no execute `$3`, then those with some `$4`, and the item itself
/// `$5` last, so a mode without search on a folder can't block the descent.
/// Files with no execute go first, and `$3` never adds any, so each file
/// changes once.
const CHMOD_TREE: &str = "find \"$1\" -mindepth 1 -type d -exec chmod \"$2\" {} +; \
                          find \"$1\" -mindepth 1 -type f ! -perm /111 -exec chmod \"$3\" {} +; \
                          find \"$1\" -mindepth 1 -type f -perm /111 -exec chmod \"$4\" {} +; \
                          chmod \"$5\" \"$1\"";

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

    fn create(&self, path: &Path, call: Call<'_>) -> Result<()> {
        let output = self.run(&call)?;
        if output.status.success() {
            Ok(())
        } else {
            let error = call.failure(&output);
            if error.kind == ErrorKind::SudoFailed && self.exists(path).unwrap_or(false) {
                return Err(paths::occupied(path));
            }
            Err(error)
        }
    }

    pub fn create_folder(&self, path: &str) -> Result<()> {
        let path = paths::expand(path)?;
        self.create(&path, Call::new("mkdir").arg(&path).about(&path))
    }

    /// GNU dd opens the output with O_EXCL even for a zero-byte file.
    pub fn create_file(&self, path: &str) -> Result<()> {
        let path = paths::expand(path)?;
        let mut output = std::ffi::OsString::from("of=");
        output.push(&path);
        let call = Call::new("dd")
            .args(["if=/dev/null", "conv=excl", "status=none"])
            .arg(output)
            .about(&path);
        self.create(&path, call)
    }

    /// Sets `mode` on `path`, as the local backend does: with `recursive`,
    /// files below it take it as chmod's `X` would and folders take it with
    /// search added wherever read is set.
    pub fn chmod(&self, path: &str, mode: u32, recursive: bool) -> Result<()> {
        let path = paths::expand(path)?;
        let mode = Mode(mode & 0o7777);
        // Five digits, so chmod clears a folder's setuid and setgid when the
        // mode has none, as it sets them when it has.
        let octal = |mode: u32| format!("{mode:05o}");
        let call = if recursive {
            Call::new("sh")
                .args(["-c", CHMOD_TREE, "sh"])
                .arg(&path)
                .arg(octal(mode.searchable()))
                .arg(octal(mode.for_file(false)))
                .arg(octal(mode.for_file(true)))
                .arg(octal(mode.0))
        } else {
            Call::new("chmod").arg(octal(mode.0)).arg(&path)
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
