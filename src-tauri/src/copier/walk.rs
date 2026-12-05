//! The sequential copy and move: one item at a time, a folder's children in
//! the order the folder lists them.

use std::collections::HashSet;
use std::fs::{self, File};
use std::path::Path;

use super::file::carry_metadata;
use super::plan::{self, refuse_folder_at, resolve_source, Planned, Source};
use super::progress::Tally;
use super::stage::{self, StagedReplace};
use super::symlink::copy_link;
use super::{is_cancel, settle, CopyItem, Symlinks};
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
            Action::Copy => walk.copy_tree(
                &item.from,
                &item.to,
                item.overwrite,
                item.symlinks,
                Faults::Collect(&mut failures),
            ),
            Action::Move => walk.move_tree(&item.from, &item.to, item.overwrite, item.symlinks),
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
        }
    }

    pub(super) fn emit(&mut self, current: Option<&Path>, force: bool) {
        self.tally.emit(current, force, &mut self.report);
    }

    /// Waits out a pause, and fails at `path` on a cancel.
    pub(super) fn check(&mut self, path: &Path) -> Result<()> {
        (self.checkpoint)(Some(path))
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
                paths::ensure_free(to, overwrite)?;
                copy_link(from, to, overwrite)?;
                self.tally.entry_done();
                self.emit(Some(from), true);
                return Ok(());
            }
            Source::Item(metadata) => metadata,
        };

        paths::ensure_free(to, overwrite)?;

        if !metadata.is_dir() {
            refuse_folder_at(to, overwrite)?;
            return self.write_file(from, to, &metadata, overwrite);
        }

        if overwrite && paths::exists(to)? {
            return Err(paths::wrong_type(to));
        }

        make_folder(to)?;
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
    ) -> Result<()> {
        self.check(from)?;

        let source = fs::symlink_metadata(from)
            .map_err(|error| Error::io("Unable to read source metadata", from, error))?;

        if source.file_type().is_symlink() && matches!(symlinks, Symlinks::Follow) {
            return self.move_by_copy(from, to, overwrite, symlinks);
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
        match stage::commit(from, to, overwrite) {
            Ok(()) => {
                let size = plan::measure(to, symlinks, &mut HashSet::new(), &mut self.checkpoint)?;
                self.tally.moved(size);
                self.emit(Some(to), true);
                Ok(())
            }
            Err(error) if stage::crosses_devices(&error) => {
                self.move_by_copy(from, to, overwrite, symlinks)
            }
            Err(error) => Err(Error::io("Unable to move item", from, error)),
        }
    }

    /// Copies `from` whole into a hidden stage beside `to`, places it, and
    /// only then removes `from`. Any failure before placing removes the
    /// stage and keeps the source.
    fn move_by_copy(
        &mut self,
        from: &Path,
        to: &Path,
        overwrite: bool,
        symlinks: Symlinks,
    ) -> Result<()> {
        let stage = StagedReplace::for_move(to)?;

        self.copy_tree(from, stage.path(), false, symlinks, Faults::Stop)?;
        self.check(from)?;
        stage.finish_move(to, overwrite)?;

        local::remove(from)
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
