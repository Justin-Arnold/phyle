//! Copying entries out of an archive: a file or a whole folder to a chosen
//! place, or one file into a fresh temporary folder to open it. An entry
//! is written whole into a stage beside where it goes, then moved into
//! place; its permission bits are not kept.

use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::browse;
use super::entry::{self, lies_under};
use super::error;
use super::read::{self, visit, Flow, Scope};
use super::stage::Stage;
use super::{uri, ArchiveRef, PackFormat};
use crate::copier::{unstaged, StagedReplace};
use crate::error::{Error, ErrorKind, Result};
use crate::model::EntryKind;
use crate::opened;

/// Copies the entry `at` names, file or folder, to `destination`, through
/// a stage named `stage`, or a random name without one. `before` runs
/// before each entry is written, with where it goes: an error from it stops
/// the copy there, and throws the stage away.
pub(super) fn extract<B, W>(
    at: &ArchiveRef,
    destination: &Path,
    overwrite: bool,
    stage: Option<&str>,
    mut before: B,
    mut wrote: W,
) -> Result<()>
where
    B: FnMut(&Path) -> Result<()>,
    W: FnMut(u64) -> Result<()>,
{
    let format = browse::browsable(at.file())?;

    if at.inner().is_empty() {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Choose files or folders inside the archive to copy out.",
        )
        .at(uri::compose(at.file(), "")));
    }

    let info = browse::find(at)?.ok_or_else(|| error::missing(at))?;

    match info.kind {
        EntryKind::File | EntryKind::Directory => {}
        EntryKind::Symlink => return Err(error::link_entry(&info.path)),
        EntryKind::Other => return Err(error::odd_entry(&info.path)),
    }

    preflight(at, format)?;
    check_destination(destination, info.kind, overwrite)?;

    let staged = StagedReplace::named(destination, stage, "extract")?;
    let root = staged.path().to_path_buf();
    let selected = at.inner();
    read::open(at.file(), format, Scope::Entry)?.read(&mut visit(|item, contents| {
        let Some(path) = item.path()? else {
            return Ok(Flow::Continue(()));
        };
        if !selects(selected, path) {
            return Ok(Flow::Continue(()));
        }
        let Some(info) = item.extractable()? else {
            return Ok(Flow::Continue(()));
        };
        let Some(relative) = relative_to(selected, &info.path) else {
            return Ok(Flow::Continue(()));
        };

        let (output, shown) = if relative.as_os_str().is_empty() {
            (root.clone(), destination.to_path_buf())
        } else {
            (root.join(&relative), destination.join(&relative))
        };
        let size = info.size.unwrap_or(0);
        before(&shown)?;
        place(
            contents, info.kind, &output, false, size, item.mode, &mut wrote,
        )
        .map_err(|error| unstaged(error, &root, destination))?;
        Ok(Flow::Continue(()))
    }))?;

    before(destination)?;
    if info.kind == EntryKind::File && overwrite {
        staged.finish(destination)
    } else {
        staged.place_new(destination)
    }
}

/// Copies the file `at` names into a new folder of its own among this
/// Phyle's opened copies (see [`opened`]), and returns the copy's path.
pub(super) fn materialize(at: &ArchiveRef) -> Result<PathBuf> {
    let info = browse::find(at)?.ok_or_else(|| error::missing(at))?;

    if info.kind == EntryKind::Directory {
        return Err(
            Error::new(ErrorKind::NotAFile, "Choose a file inside the archive.").at(at.uri()),
        );
    }

    let folder = opened::new_folder(opened::Kind::Archive, info.size)?;

    let target = folder.join(entry::leaf(&info.path));
    extract(at, &target, true, None, |_| Ok(()), |_| Ok(()))?;
    opened::private_file(&target)?;
    Ok(target)
}

/// See [`ArchiveRef::read_head`].
pub(super) fn read_head(at: &ArchiveRef, limit: u64) -> Result<(Vec<u8>, bool)> {
    let format = browse::browsable(at.file())?;
    let mut head = None;

    read::open(at.file(), format, Scope::Entry)?.read(&mut visit(|item, contents| {
        if item.path()? != Some(at.inner()) {
            return Ok(Flow::Continue(()));
        }
        let Some(info) = item.extractable()? else {
            return Ok(Flow::Continue(()));
        };
        if info.kind != EntryKind::File {
            return Err(
                Error::new(ErrorKind::NotAFile, "Choose a file inside the archive.").at(at.uri()),
            );
        }

        let mut bytes = Vec::new();
        contents
            .take(limit.saturating_add(1))
            .read_to_end(&mut bytes)
            .map_err(|error| error::from_io("Unable to read archive entry", at.file(), error))?;
        let truncated = bytes.len() as u64 > limit;
        bytes.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
        head = Some((bytes, truncated));
        Ok(Flow::Break(()))
    }))?;

    head.ok_or_else(|| error::missing(at))
}

/// Checks every entry that would be copied before anything is written, so a
/// link or odd entry deep in a folder stops the copy before it starts.
fn preflight(at: &ArchiveRef, format: PackFormat) -> Result<()> {
    read::open(at.file(), format, Scope::Entry)?.scan(&mut visit(|item, _| {
        if let Some(path) = item.path()? {
            if selects(at.inner(), path) {
                item.extractable()?;
            }
        }
        Ok(Flow::Continue(()))
    }))
}

/// Refuses a destination that is taken, unless overwriting a file with a
/// file.
fn check_destination(destination: &Path, kind: EntryKind, overwrite: bool) -> Result<()> {
    let metadata = match fs::symlink_metadata(destination) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(Error::io(
                "Unable to read destination metadata",
                destination,
                error,
            ))
        }
    };
    let taken = |kind: ErrorKind, message: &str| {
        Error::new(kind, message).at(destination.to_string_lossy().into_owned())
    };

    if !overwrite {
        return Err(taken(
            ErrorKind::Exists,
            "An item already exists at the destination.",
        ));
    }

    if kind == EntryKind::Directory || metadata.is_dir() {
        return Err(taken(
            ErrorKind::TypeConflict,
            "The existing destination has an incompatible type.",
        ));
    }

    Ok(())
}

/// Whether the entry at `path` is the selected one or inside it.
fn selects(selected: &str, path: &str) -> bool {
    path == selected || lies_under(path, selected)
}

/// Where `path` lands relative to the copy of `selected`.
fn relative_to(selected: &str, path: &str) -> Option<PathBuf> {
    if path == selected {
        return Some(PathBuf::new());
    }

    path.strip_prefix(selected)?
        .strip_prefix('/')
        .map(PathBuf::from)
}

/// Writes one entry at `output`: a folder, or a file of `size` bytes staged
/// beside it and moved into place once it is whole, with the entry's
/// permission bits, as unpacking the whole archive gives it. Setuid, setgid
/// and sticky are left off.
fn place(
    contents: &mut dyn Read,
    kind: EntryKind,
    output: &Path,
    overwrite: bool,
    size: u64,
    mode: Option<u32>,
    wrote: &mut dyn FnMut(u64) -> Result<()>,
) -> Result<()> {
    if kind == EntryKind::Directory {
        return fs::create_dir_all(output)
            .map_err(|error| Error::io("Unable to create extracted directory", output, error));
    }

    if kind != EntryKind::File {
        return Err(error::odd_entry(&output.to_string_lossy()));
    }

    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            Error::io("Unable to create extracted parent directory", parent, error)
        })?;
    }

    let (stage, mut file) = Stage::create(output)?;
    let mut counting = Counting {
        contents,
        wrote,
        stopped: None,
    };
    let copied = io::copy(&mut counting, &mut file);
    if let Some(stopped) = counting.stopped {
        return Err(stopped);
    }
    let copied =
        copied.map_err(|error| Error::io("Unable to write extracted file", output, error))?;

    if copied != size {
        return Err(Error::new(
            ErrorKind::CorruptArchive,
            format!("The archive entry ended after {copied} bytes; expected {size} bytes."),
        )
        .at(output.to_string_lossy().into_owned()));
    }

    file.flush()
        .map_err(|error| Error::io("Unable to flush extracted file", output, error))?;
    if let Some(mode) = mode {
        file.set_permissions(fs::Permissions::from_mode(mode & 0o777))
            .map_err(|error| {
                Error::io("Unable to apply extracted file permissions", output, error)
            })?;
    }
    file.sync_all()
        .map_err(|error| Error::io("Unable to sync extracted file", output, error))?;
    drop(file);

    stage.commit(output, overwrite)
}

/// An entry's contents, telling `wrote` the bytes of each read. When
/// `wrote` fails, for a cancel, the read stops and keeps its error.
struct Counting<'a> {
    contents: &'a mut dyn Read,
    wrote: &'a mut dyn FnMut(u64) -> Result<()>,
    stopped: Option<Error>,
}

impl Read for Counting<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let read = self.contents.read(buffer)?;
        if let Err(error) = (self.wrote)(read as u64) {
            self.stopped = Some(error);
            return Err(io::Error::other("stopped"));
        }
        Ok(read)
    }
}
