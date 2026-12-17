//! Changing local items: creating, chmod, renaming and removing.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::Mode;
use crate::error::{Error, Result};
use crate::{copier, paths};

fn create_error(action: &str, path: &Path, error: std::io::Error) -> Error {
    if error.kind() == std::io::ErrorKind::AlreadyExists {
        paths::occupied(path)
    } else {
        Error::io(action, path, error)
    }
}

pub(super) fn create_folder(path: &Path) -> Result<()> {
    fs::create_dir(path).map_err(|error| create_error("Unable to create directory", path, error))
}

/// Creates an empty file, refusing to touch anything already at `path`.
pub(super) fn create_file(path: &Path) -> Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map(drop)
        .map_err(|error| create_error("Unable to create file", path, error))
}

/// Sets `mode` on `path`. With `recursive`, everything below a folder changes
/// first, as chmod's `X` would: files take `mode`'s read and write, its
/// execute only when they already had some, and never its special bits;
/// folders take it with search added wherever read is set, so the tree
/// stays navigable; symlinks are skipped. The item itself changes last, so
/// a mode without search can't block the descent.
pub(super) fn chmod(path: &Path, mode: u32, recursive: bool) -> Result<()> {
    if recursive {
        let metadata = fs::symlink_metadata(path)
            .map_err(|error| Error::io("Unable to read item metadata", path, error))?;

        if metadata.is_dir() {
            chmod_below(path, mode, Mode(mode).searchable())?;
        }
    }

    set_mode(path, mode)
}

fn chmod_below(folder: &Path, mode: u32, folder_mode: u32) -> Result<()> {
    let children = fs::read_dir(folder)
        .map_err(|error| Error::io("Unable to read source directory", folder, error))?;

    for child in children {
        let child =
            child.map_err(|error| Error::io("Unable to read directory entry", folder, error))?;
        let path = child.path();
        let metadata = fs::symlink_metadata(&path)
            .map_err(|error| Error::io("Unable to read item metadata", &path, error))?;

        if metadata.file_type().is_symlink() {
            continue;
        }

        if metadata.is_dir() {
            chmod_below(&path, mode, folder_mode)?;
            set_mode(&path, folder_mode)?;
        } else {
            let executable = metadata.permissions().mode() & 0o111 != 0;
            set_mode(&path, Mode(mode).for_file(executable))?;
        }
    }

    Ok(())
}

fn set_mode(path: &Path, mode: u32) -> Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| Error::io("Unable to set permissions", path, error))
}

/// Renames `from` to `to`, refusing when anything is already at `to`.
pub(super) fn rename(from: &Path, to: &Path) -> Result<()> {
    copier::rename_no_replace(from, to).map_err(|error| {
        if error.kind() == std::io::ErrorKind::AlreadyExists {
            paths::occupied(to)
        } else {
            Error::io("Unable to rename item", from, error)
        }
    })
}

/// Removes `path` like [`remove`], one entry at a time, never following a
/// symlink: `checkpoint` runs before each entry goes, so a long delete can
/// pause or stop, and `removed` after, so it can report. A delete that
/// stops leaves what it hadn't reached.
pub(crate) fn remove_each<C, R>(path: &Path, mut checkpoint: C, mut removed: R) -> Result<()>
where
    C: FnMut(&Path) -> Result<()>,
    R: FnMut(&Path),
{
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| Error::io("Unable to read item before delete", path, error))?;

    if !metadata.is_dir() {
        checkpoint(path)?;
        fs::remove_file(path).map_err(|error| Error::io("Unable to delete file", path, error))?;
        removed(path);
        return Ok(());
    }

    // Folders go after what they hold: each is visited twice, first to list
    // it, then, once its children are gone, to remove it.
    let mut folders = vec![(path.to_path_buf(), false)];

    while let Some((folder, listed)) = folders.pop() {
        checkpoint(&folder)?;

        if listed {
            fs::remove_dir(&folder)
                .map_err(|error| Error::io("Unable to delete directory", &folder, error))?;
            removed(&folder);
            continue;
        }

        // A folder swapped for a symlink since it was listed is left alone,
        // so the delete never reaches through a link.
        let still_folder = fs::symlink_metadata(&folder)
            .map_err(|error| Error::io("Unable to read item before delete", &folder, error))?
            .is_dir();
        if !still_folder {
            return Err(Error::new(
                crate::error::ErrorKind::TypeConflict,
                "The folder changed while it was being deleted.",
            )
            .at(folder.to_string_lossy()));
        }

        folders.push((folder.clone(), true));
        let children = fs::read_dir(&folder)
            .map_err(|error| Error::io("Unable to delete directory", &folder, error))?;

        for child in children {
            let child =
                child.map_err(|error| Error::io("Unable to delete directory", &folder, error))?;
            let path = child.path();
            let kind = child
                .file_type()
                .map_err(|error| Error::io("Unable to read item before delete", &path, error))?;

            if kind.is_dir() {
                folders.push((path, false));
            } else {
                checkpoint(&path)?;
                fs::remove_file(&path)
                    .map_err(|error| Error::io("Unable to delete file", &path, error))?;
                removed(&path);
            }
        }
    }

    Ok(())
}

/// Removes `path`: a folder with everything in it, or a file or symlink. A
/// symlink to a folder loses only the link.
pub(crate) fn remove(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| Error::io("Unable to read item before delete", path, error))?;

    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        fs::remove_dir_all(path)
            .map_err(|error| Error::io("Unable to delete directory", path, error))
    } else {
        fs::remove_file(path).map_err(|error| Error::io("Unable to delete file", path, error))
    }
}
