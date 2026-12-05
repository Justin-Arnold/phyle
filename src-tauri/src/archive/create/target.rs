//! Making ready the place a new archive is written: its name must fit the
//! format, its folder is created, what is there is cleared when replacing,
//! and it may not be one of the sources or lie inside one.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::archive::PackFormat;
use crate::error::{Error, ErrorKind, Result};

pub(super) fn prepare(
    sources: &[PathBuf],
    destination: &Path,
    overwrite: bool,
    format: PackFormat,
) -> Result<()> {
    let refuse = |kind: ErrorKind, message: String| {
        Error::new(kind, message).at(destination.to_string_lossy().into_owned())
    };
    let name = destination
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let extension = format.extension();

    if !name.ends_with(extension) {
        return Err(refuse(
            ErrorKind::InvalidPath,
            format!("{} archive names must end in {extension}.", format.label()),
        ));
    }

    let parent = destination.parent().ok_or_else(|| {
        refuse(
            ErrorKind::InvalidPath,
            "Unable to resolve the archive destination folder.".into(),
        )
    })?;
    fs::create_dir_all(parent)
        .map_err(|error| Error::io("Unable to create archive destination folder", parent, error))?;

    if destination.exists() {
        if destination.is_dir() {
            return Err(refuse(
                ErrorKind::TypeConflict,
                "A folder already exists with that archive name.".into(),
            ));
        }

        if !overwrite {
            return Err(refuse(
                ErrorKind::Exists,
                "A file already exists with that archive name.".into(),
            ));
        }

        fs::remove_file(destination)
            .map_err(|error| Error::io("Unable to replace existing archive", destination, error))?;
    }

    let real_parent = fs::canonicalize(parent).map_err(|error| {
        Error::io(
            "Unable to resolve archive destination folder",
            parent,
            error,
        )
    })?;
    let file_name = destination.file_name().ok_or_else(|| {
        refuse(
            ErrorKind::InvalidPath,
            "Unable to resolve the archive destination name.".into(),
        )
    })?;
    let real_destination = real_parent.join(file_name);

    for source in sources {
        let metadata = fs::symlink_metadata(source)
            .map_err(|error| Error::io("Unable to read archive source metadata", source, error))?;
        let real_source = real_path(source, &metadata)?;

        if real_source == real_destination {
            return Err(refuse(
                ErrorKind::InvalidPath,
                "The archive destination cannot be one of the selected files.".into(),
            ));
        }

        if metadata.is_dir() && real_destination.starts_with(&real_source) {
            return Err(refuse(
                ErrorKind::InvalidPath,
                "The archive destination cannot be inside one of the selected folders.".into(),
            ));
        }
    }

    Ok(())
}

/// Where `path` really is. A link is placed by its folder, not followed.
fn real_path(path: &Path, metadata: &fs::Metadata) -> Result<PathBuf> {
    if !metadata.file_type().is_symlink() {
        return fs::canonicalize(path)
            .map_err(|error| Error::io("Unable to resolve archive source", path, error));
    }

    let refuse = |message: String| {
        Error::new(ErrorKind::InvalidInput, message).at(path.to_string_lossy().into_owned())
    };
    let parent = path
        .parent()
        .ok_or_else(|| refuse("Unable to resolve the selected item folder.".into()))?;
    let file_name = path
        .file_name()
        .ok_or_else(|| refuse("Unable to archive a path without a file name.".into()))?;
    let real_parent = if parent.as_os_str().is_empty() {
        std::env::current_dir().map_err(|error| {
            refuse(format!(
                "Unable to resolve the selected item folder: {error}"
            ))
        })?
    } else {
        fs::canonicalize(parent)
            .map_err(|error| Error::io("Unable to resolve archive source folder", parent, error))?
    };

    Ok(real_parent.join(file_name))
}
