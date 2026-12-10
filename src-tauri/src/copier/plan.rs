//! Before anything is written: resolving each item's paths, refusing a
//! folder bound for inside itself, and measuring what a batch holds.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::{is_cancel, CopyItem, Symlinks};
use crate::error::{Error, ErrorKind, Result};
use crate::paths;

/// A source as a copy sees it.
pub(super) enum Source {
    /// A symlink that is copied as a link.
    Link,
    /// Anything else, a followed symlink by its target's metadata.
    Item(fs::Metadata),
}

/// What `from` is to a copy that treats symlinks as `symlinks` says.
pub(super) fn resolve_source(from: &Path, symlinks: Symlinks) -> Result<Source> {
    let own = fs::symlink_metadata(from)
        .map_err(|error| Error::io("Unable to read source metadata", from, error))?;

    if !own.file_type().is_symlink() {
        return Ok(Source::Item(own));
    }

    match symlinks {
        Symlinks::Preserve => Ok(Source::Link),
        Symlinks::Follow => fs::metadata(from)
            .map(Source::Item)
            .map_err(|error| Error::io("Unable to read symlink target metadata", from, error)),
    }
}

/// Records folder `from` as entered, failing when it was entered before: a
/// symlink loop, followed.
pub(super) fn enter(from: &Path, entered: &mut HashSet<PathBuf>) -> Result<()> {
    let real = fs::canonicalize(from)
        .map_err(|error| Error::io("Unable to resolve source directory", from, error))?;

    if entered.insert(real) {
        Ok(())
    } else {
        Err(
            Error::new(ErrorKind::Cycle, "Refusing to transfer a directory cycle.")
                .at(from.to_string_lossy()),
        )
    }
}

/// With `overwrite` on, refuses to replace a folder at `to` with a file.
pub(super) fn refuse_folder_at(to: &Path, overwrite: bool) -> Result<()> {
    if overwrite && paths::exists(to)? {
        let target = fs::symlink_metadata(to)
            .map_err(|error| Error::io("Unable to read destination metadata", to, error))?;

        if target.is_dir() {
            return Err(paths::wrong_type(to));
        }
    }

    Ok(())
}

/// A [`CopyItem`] with its paths expanded.
#[derive(Debug, Clone)]
pub(super) struct Planned {
    pub(super) from: PathBuf,
    pub(super) to: PathBuf,
    pub(super) overwrite: bool,
    pub(super) symlinks: Symlinks,
    /// The name of its stage, when a job runs it.
    pub(super) stage: Option<String>,
    pub(super) placing: Option<super::Placing>,
}

impl Planned {
    /// Expands every item, failing the whole batch when one is a folder
    /// bound for inside itself.
    pub(super) fn resolve_all(items: &[CopyItem]) -> Result<Vec<Self>> {
        items
            .iter()
            .map(|item| {
                let planned = Self {
                    from: paths::expand(&item.from)?,
                    to: paths::expand(&item.to)?,
                    overwrite: item.overwrite,
                    symlinks: item.symlinks,
                    stage: item.stage.clone(),
                    placing: item.placing.clone(),
                };
                planned.refuse_into_itself()?;
                Ok(planned)
            })
            .collect()
    }

    /// Refuses a folder whose destination is the folder itself or below it,
    /// with symlinks along either path resolved. A source that can't be read
    /// is left for the copy to report.
    fn refuse_into_itself(&self) -> Result<()> {
        let Ok(Source::Item(metadata)) = resolve_source(&self.from, self.symlinks) else {
            return Ok(());
        };

        if !metadata.is_dir() {
            return Ok(());
        }

        let source = fs::canonicalize(&self.from)
            .map_err(|error| Error::io("Unable to resolve source directory", &self.from, error))?;
        let destination = resolve_partly(&self.to).map_err(|error| {
            Error::io("Unable to resolve destination directory", &self.to, error)
        })?;

        if destination.starts_with(&source) {
            return Err(Error::new(
                ErrorKind::InvalidPath,
                "A folder cannot be copied or moved into itself or one of its descendants.",
            )
            .at(self.to.to_string_lossy()));
        }

        Ok(())
    }
}

/// `path` with its nearest existing ancestor resolved and the missing rest
/// put back on. An empty path is the current folder.
pub(super) fn resolve_partly(path: &Path) -> io::Result<PathBuf> {
    let mut ancestor = if path.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        path.to_path_buf()
    };
    let mut missing = Vec::new();

    loop {
        match fs::canonicalize(&ancestor) {
            Ok(mut resolved) => {
                resolved.extend(missing.iter().rev());
                return Ok(resolved);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let Some(name) = ancestor.file_name().map(|name| name.to_os_string()) else {
                    return Err(error);
                };
                missing.push(name);
                if !ancestor.pop() || ancestor.as_os_str().is_empty() {
                    ancestor = PathBuf::from(".");
                }
            }
            Err(error) => return Err(error),
        }
    }
}

/// The bytes and entries below and including an item.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Size {
    pub(super) bytes: u64,
    pub(super) entries: u64,
}

impl Size {
    fn one(bytes: u64) -> Self {
        Self { bytes, entries: 1 }
    }

    fn add(&mut self, other: Self) {
        self.bytes = self.bytes.saturating_add(other.bytes);
        self.entries = self.entries.saturating_add(other.entries);
    }
}

/// Measures each item, keeping those that can be read. One that can't is
/// added to `failures` instead of stopping the batch; a cancel stops it.
pub(super) fn measure_all<C>(
    items: &[Planned],
    checkpoint: &mut C,
    failures: &mut Vec<Error>,
) -> Result<(Vec<Planned>, Size)>
where
    C: FnMut(Option<&Path>) -> Result<()>,
{
    let mut total = Size::default();
    let mut entered = HashSet::new();
    let mut kept = Vec::new();

    for item in items {
        checkpoint(Some(&item.from))?;

        match measure(&item.from, item.symlinks, &mut entered, checkpoint) {
            Ok(size) => {
                total.add(size);
                kept.push(item.clone());
            }
            Err(error) if is_cancel(&error) => return Err(error),
            Err(error) => failures.push(error),
        }
    }

    Ok((kept, total))
}

/// The size of `path`. Below the top, what can't be read is skipped, so the
/// size is an estimate; the copy itself reports those failures.
pub(super) fn measure<C>(
    path: &Path,
    symlinks: Symlinks,
    entered: &mut HashSet<PathBuf>,
    checkpoint: &mut C,
) -> Result<Size>
where
    C: FnMut(Option<&Path>) -> Result<()>,
{
    checkpoint(Some(path))?;

    let metadata = match resolve_source(path, symlinks)? {
        Source::Link => return Ok(Size::one(0)),
        Source::Item(metadata) => metadata,
    };

    if !metadata.is_dir() {
        return Ok(Size::one(metadata.len()));
    }

    enter(path, entered)?;

    let mut total = Size::one(0);
    let children = fs::read_dir(path)
        .map_err(|error| Error::io("Unable to read source directory", path, error))?;

    for child in children.flatten() {
        match measure(&child.path(), symlinks, entered, checkpoint) {
            Ok(size) => total.add(size),
            Err(error) if is_cancel(&error) => return Err(error),
            Err(_) => {}
        }
    }

    Ok(total)
}
