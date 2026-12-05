//! Changing local items: creating, chmod, renaming and removing.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use super::Mode;
use crate::error::{Error, Result};

pub(super) fn create_folder(path: &Path) -> Result<()> {
    fs::create_dir(path).map_err(|error| Error::io("Unable to create directory", path, error))
}

/// Creates an empty file, refusing to touch anything already at `path`.
pub(super) fn create_file(path: &Path) -> Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map(drop)
        .map_err(|error| Error::io("Unable to create file", path, error))
}

/// Sets `mode` on `path`. With `recursive`, everything below a folder changes
/// first: files take `mode`, folders take it with search added wherever read
/// is set, so the tree stays navigable, and symlinks are skipped. The item
/// itself changes last, so a mode without search can't block the descent.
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
            set_mode(&path, mode)?;
        }
    }

    Ok(())
}

fn set_mode(path: &Path, mode: u32) -> Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| Error::io("Unable to set permissions", path, error))
}

/// Renames `from` to `to`, replacing a file already at `to`.
pub(super) fn rename(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).map_err(|error| Error::io("Unable to rename item", from, error))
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
