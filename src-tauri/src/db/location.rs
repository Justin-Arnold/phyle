//! Where the database file lives, and keeping it private: the folder is
//! 0700 and the file 0600, since the file holds the user's settings.

use std::fs::{self, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::error::{Error, ErrorKind, Result};

/// The folder under the data home, the same one Tauri uses for app data.
const APP_FOLDER: &str = "xyz.lab118.phyle";
const FILE_NAME: &str = "phyle.db";

const FOLDER_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

/// `$XDG_DATA_HOME/xyz.lab118.phyle/phyle.db`.
pub(super) fn store_file() -> Result<PathBuf> {
    Ok(xdg_data_home()?.join(APP_FOLDER).join(FILE_NAME))
}

/// `$XDG_DATA_HOME`, or `~/.local/share` when it is unset or not absolute.
fn xdg_data_home() -> Result<PathBuf> {
    if let Some(folder) = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
    {
        return Ok(folder);
    }

    let home = std::env::var_os("HOME").ok_or_else(|| {
        Error::new(
            ErrorKind::Missing,
            "Unable to locate the home directory for the app store.",
        )
    })?;
    Ok(PathBuf::from(home).join(".local/share"))
}

/// Creates the folder and an empty file if they are missing, and makes both
/// private before SQLite opens the file.
pub(super) fn prepare(path: &Path) -> Result<()> {
    let Some(folder) = path.parent() else {
        return Err(Error::new(
            ErrorKind::InvalidPath,
            "The app store path has no parent directory.",
        )
        .at(path.to_string_lossy()));
    };

    fs::create_dir_all(folder).map_err(failed("Unable to create app store directory", folder))?;
    fs::set_permissions(folder, Permissions::from_mode(FOLDER_MODE)).map_err(failed(
        "Unable to secure app store directory permissions",
        folder,
    ))?;

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(FILE_MODE)
        .open(path)
        .map_err(failed("Unable to create app store", path))?;
    file.set_permissions(Permissions::from_mode(FILE_MODE))
        .map_err(failed("Unable to secure app store permissions", path))
}

/// Makes the file private again, after SQLite may have recreated it.
pub(super) fn lock_down(path: &Path) -> Result<()> {
    fs::set_permissions(path, Permissions::from_mode(FILE_MODE))
        .map_err(failed("Unable to secure app store permissions", path))
}

/// Moves the file at `path` to `<name>.old` beside it, or to `<name>.old.2`
/// and on when that is taken, and returns where it went.
pub(super) fn keep_aside(path: &Path) -> Result<PathBuf> {
    let name = path
        .file_name()
        .map_or_else(|| FILE_NAME.into(), |name| name.to_string_lossy());
    let mut kept = path.with_file_name(format!("{name}.old"));
    let mut count = 2;
    while kept.exists() {
        kept = path.with_file_name(format!("{name}.old.{count}"));
        count += 1;
    }

    fs::rename(path, &kept).map_err(failed("Unable to set aside the earlier app store", path))?;
    Ok(kept)
}

/// Words an I/O failure at `path` as a database error "{action}: {error}".
fn failed<'a>(action: &'a str, path: &'a Path) -> impl FnOnce(io::Error) -> Error + 'a {
    move |error| Error::new(ErrorKind::Db, format!("{action}: {error}")).at(path.to_string_lossy())
}
