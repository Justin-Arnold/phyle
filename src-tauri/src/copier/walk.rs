//! The sequential copy and move: one item at a time, a folder's children in
//! the order the folder lists them.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::Path;

use super::file::carry_metadata;
use super::left;
use super::plan::{self, refuse_folder_at, resolve_source, Planned, Source};
use super::progress::Tally;
use super::stage::{self, unstaged, StagedReplace};
use super::symlink::copy_link;
use super::{is_cancel, settle, CopyItem, Placing, Symlinks};
use crate::backend::local;
use crate::error::{Error, Result};
use crate::model::Progress;
use crate::paths;

/// What a batch does with each item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    Copy,
    Move,
}

/// Copies or moves a batch, item by item. See [`super::copy_all`].
pub(super) fn run<F, C>(action: Action, items: &[CopyItem], report: F, checkpoint: C) -> Result<()>
where
    F: FnMut(Progress),
    C: FnMut(Option<&Path>) -> Result<()>,
{
    let planned = Planned::resolve_all(items)?;
    let mut walk = Walk::new(report, checkpoint);
    let mut failures = Vec::new();
    let (kept, size) = plan::measure_all(&planned, &mut walk.checkpoint, &mut failures)?;

    walk.tally = Tally::sized(size);
    walk.emit(None, true);

    for item in kept {
        walk.check(&item.from)?;

        let done = match action {
            Action::Copy => walk.copy_item(&item, &mut failures),
            Action::Move => walk.move_tree(
                &item.from,
                &item.to,
                item.overwrite,
                item.symlinks,
                item.stage.as_deref(),
                item.placing.as_ref(),
            ),
        };

        match done {
            Ok(()) => {}
            Err(error) if is_cancel(&error) => return Err(error),
            Err(error) => failures.push(error),
        }
    }

    walk.tally.complete();
    walk.emit(None, true);
    settle(failures)
}

/// Where a tree copy puts a failure below its top item: collected, so the
/// rest of the tree still copies, or returned, so the copy stops.
pub(super) enum Faults<'a> {
    Collect(&'a mut Vec<Error>),
    Stop,
}

impl Faults<'_> {
    fn absorb(&mut self, error: Error) -> Result<()> {
        match self {
            Self::Collect(failures) => {
                failures.push(error);
                Ok(())
            }
            Self::Stop => Err(error),
        }
    }

    fn reborrow(&mut self) -> Faults<'_> {
        match self {
            Self::Collect(failures) => Faults::Collect(failures),
            Self::Stop => Faults::Stop,
        }
    }
}

/// One sequential copy or move: its counts, where progress goes, and the
/// checkpoint that pauses or cancels it.
pub(super) struct Walk<F, C> {
    pub(super) tally: Tally,
    report: F,
    pub(super) checkpoint: C,
    /// Whether the copy carries on in a stage an earlier run left: see
    /// [`left`].
    continuing: bool,
}

impl<F, C> Walk<F, C>
where
    F: FnMut(Progress),
    C: FnMut(Option<&Path>) -> Result<()>,
{
    pub(super) fn new(report: F, checkpoint: C) -> Self {
        Self {
            tally: Tally::default(),
            report,
            checkpoint,
            continuing: false,
        }
    }

    pub(super) fn emit(&mut self, current: Option<&Path>, force: bool) {
        self.tally.emit(current, force, &mut self.report);
    }

    /// Waits out a pause, and fails at `path` on a cancel.
    pub(super) fn check(&mut self, path: &Path) -> Result<()> {
        (self.checkpoint)(Some(path))
    }

    /// Copies `item` whole into its stage beside its destination, then puts
    /// the stage in place. A link is made in place, since making one is a
    /// single step. A file that fails is thrown away; a folder whose
    /// contents partly failed is placed with what copied, each failure
    /// joining `failures`. A cancel throws the stage away.
    pub(super) fn copy_item(&mut self, item: &Planned, failures: &mut Vec<Error>) -> Result<()> {
        let (from, to, overwrite) = (item.from.as_path(), item.to.as_path(), item.overwrite);
        self.check(from)?;

        let metadata = match resolve_source(from, item.symlinks)? {
            Source::Link => {
                return self.copy_tree(from, to, overwrite, item.symlinks, Faults::Stop)
            }
            Source::Item(metadata) => metadata,
        };

        // What's in the way is found before the copy, not after it.
        paths::ensure_free(to, overwrite)?;
        if metadata.is_dir() {
            if overwrite && paths::exists(to)? {
                return Err(paths::wrong_type(to));
            }
        } else {
            refuse_folder_at(to, overwrite)?;
        }

        let (stage, left) =
            StagedReplace::continued(to, item.stage.as_deref(), "copy", metadata.is_dir())?;
        let before = failures.len();
        self.continuing = left;
        let copied = self.copy_tree(
            from,
            stage.path(),
            false,
            item.symlinks,
            Faults::Collect(failures),
        );
        self.continuing = false;
        for failure in &mut failures[before..] {
            *failure = unstaged(failure.clone(), stage.path(), to);
        }
        copied.map_err(|error| unstaged(error, stage.path(), to))?;
        self.check(from)?;

        let replacing = overwrite && !metadata.is_dir();
        if replacing {
            stage.flush(to)?;
        }
        Placing::before(item.placing.as_ref(), stage.path());
        if replacing {
            stage.finish(to)
        } else {
            stage.place_new(to)
        }
    }

    /// Copies `from` to `to`, a folder with everything in it. A folder's
    /// times and permissions are set after its children, which would
    /// otherwise change them.
    pub(super) fn copy_tree(
        &mut self,
        from: &Path,
        to: &Path,
        overwrite: bool,
        symlinks: Symlinks,
        mut faults: Faults,
    ) -> Result<()> {
        self.check(from)?;

        let metadata = match resolve_source(from, symlinks)? {
            Source::Link => {
                if self.continuing {
                    left::keep(from, to, None)?;
                }
                paths::ensure_free(to, overwrite)?;
                copy_link(from, to, overwrite)?;
                self.tally.entry_done();
                self.emit(Some(from), true);
                return Ok(());
            }
            Source::Item(metadata) => metadata,
        };

        let kept = self.continuing && left::keep(from, to, Some(&metadata))?;
        if kept && !metadata.is_dir() {
            // A file copied whole before: its bytes count as copied.
            self.tally.file_started(metadata.len());
            self.tally.advance(metadata.len());
            self.tally.file_done();
            self.emit(Some(from), false);
            return Ok(());
        }
        if !kept {
            paths::ensure_free(to, overwrite)?;
        }

        if !metadata.is_dir() {
            refuse_folder_at(to, overwrite)?;
            return self.write_file(from, to, &metadata, overwrite);
        }

        if !kept {
            if overwrite && paths::exists(to)? {
                return Err(paths::wrong_type(to));
            }
            make_folder(to)?;
        }
        self.tally.entry_done();
        self.emit(Some(from), true);

        let children = fs::read_dir(from)
            .map_err(|error| Error::io("Unable to read source directory", from, error))?;

        for child in children {
            let child = match child {
                Ok(child) => child,
                Err(error) => {
                    faults.absorb(Error::io(
                        "Unable to read source directory entry",
                        from,
                        error,
                    ))?;
                    continue;
                }
            };
            let copied = self.copy_tree(
                &child.path(),
                &to.join(child.file_name()),
                overwrite,
                symlinks,
                faults.reborrow(),
            );

            match copied {
                Ok(()) => {}
                Err(error) if is_cancel(&error) => return Err(error),
                Err(error) => faults.absorb(error)?,
            }
        }

        if let Ok(folder) = File::open(to) {
            carry_metadata(&folder, &metadata);
        }

        Ok(())
    }

    /// Moves `from` to `to` by rename, or across devices (and for a followed
    /// symlink) by a complete copy before the source is removed.
    pub(super) fn move_tree(
        &mut self,
        from: &Path,
        to: &Path,
        overwrite: bool,
        symlinks: Symlinks,
        stage: Option<&str>,
        placing: Option<&Placing>,
    ) -> Result<()> {
        self.check(from)?;

        let source = fs::symlink_metadata(from)
            .map_err(|error| Error::io("Unable to read source metadata", from, error))?;

        if source.file_type().is_symlink() && matches!(symlinks, Symlinks::Follow) {
            return self.move_by_copy(from, to, overwrite, symlinks, stage, placing);
        }

        paths::ensure_free(to, overwrite)?;

        if overwrite && paths::exists(to)? {
            let target = fs::symlink_metadata(to)
                .map_err(|error| Error::io("Unable to read destination metadata", to, error))?;

            if source.is_dir() || target.is_dir() {
                return Err(paths::wrong_type(to));
            }
        }

        // The same commit as a staged replacement: without `overwrite` it
        // can't clobber an item that appeared after the check above.
        if let Some(check) = placing.and_then(|p| p.guard.as_ref()) {
            check(None)?;
        }
        match stage::commit(from, to, overwrite) {
            Ok(()) => {
                let size = plan::measure(to, symlinks, &mut HashSet::new(), &mut self.checkpoint)?;
                self.tally.moved(size);
                self.emit(Some(to), true);
                Ok(())
            }
            Err(error) if stage::crosses_devices(&error) => {
                self.move_by_copy(from, to, overwrite, symlinks, stage, placing)
            }
            Err(error) => Err(Error::io("Unable to move item", from, error)),
        }
    }

    /// Copies `from` whole into its stage beside `to`, flushes and places
    /// it, and only then removes `from`. Any failure before placing removes
    /// the stage and keeps the source.
    fn move_by_copy(
        &mut self,
        from: &Path,
        to: &Path,
        overwrite: bool,
        symlinks: Symlinks,
        stage: Option<&str>,
        placing: Option<&Placing>,
    ) -> Result<()> {
        let folder = fs::metadata(from).is_ok_and(|metadata| metadata.is_dir());
        let (stage, left) = StagedReplace::continued(to, stage, "move", folder)?;

        self.continuing = left;
        let copied = self.copy_tree(from, stage.path(), false, symlinks, Faults::Stop);
        self.continuing = false;
        copied.map_err(|error| unstaged(error, stage.path(), to))?;
        self.check(from)?;
        Placing::before(placing, stage.path());
        let verify = placing.and_then(|p| p.guard.as_ref());
        let mut placed = None;
        if let Some(check) = verify {
            use std::os::unix::fs::MetadataExt;
            check(None)?;
            placed = Some(
                fs::symlink_metadata(stage.path())
                    .map_err(|e| Error::io("Check staged copy", to, e))?
                    .ino(),
            );
        }
        stage.finish_move(to, overwrite)?;
        if let Some(check) = verify {
            check(placed)?;
        }
        local::remove(from)
    }
}

#[cfg(test)]
mod checked_moves {
    use super::*;
    use crate::backend::scratch::Scratch;
    use crate::error::ErrorKind;
    use std::sync::Arc;

    #[test]
    fn a_failed_final_check_leaves_both_the_copy_and_original() {
        let d = Scratch::new("checked-move");
        let from = d.join("in");
        let to = d.join("out");
        fs::write(&from, "original").unwrap();
        let mut placing = Placing::new(|_| {});
        let replace = from.clone();
        placing.guard = Some(Arc::new(move |placed| {
            if placed.is_some() {
                fs::write(&replace, "changed during move").unwrap();
                return Err(Error::new(ErrorKind::InvalidInput, "Source changed"));
            }
            Ok(())
        }));
        let mut walk = Walk::new(|_| {}, |_| Ok(()));
        assert!(walk
            .move_by_copy(&from, &to, false, Symlinks::Preserve, None, Some(&placing))
            .is_err());
        assert_eq!(fs::read_to_string(&from).unwrap(), "changed during move");
        assert_eq!(fs::read_to_string(&to).unwrap(), "original");
    }
}

/// Creates folder `to`, and its parents when missing. The folder itself must
/// not exist yet, so a copy never merges into a folder that appeared after
/// it was planned.
pub(super) fn make_folder(to: &Path) -> Result<()> {
    if let Some(parent) = to.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|error| {
            Error::io(
                "Unable to create destination directory parent",
                parent,
                error,
            )
        })?;
    }

    match fs::create_dir(to) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Err(paths::occupied(to)),
        Err(error) => Err(Error::io(
            "Unable to create destination directory",
            to,
            error,
        )),
    }
}
