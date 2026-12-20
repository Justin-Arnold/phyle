//! Where the database file lives, and keeping it private: the folder is
//! 0700 and the file and its write-ahead log 0600, since they hold the
//! user's settings.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::error::{Error, ErrorKind, Result};

/// The folder under the data home, the same one Tauri uses for app data.
const APP_FOLDER: &str = crate::identity::APP_ID;
const FILE_NAME: &str = "phyle.db";

const FOLDER_MODE: u32 = 0o700;
const FILE_MODE: u32 = 0o600;

/// The files SQLite keeps beside the database in write-ahead mode: the log
/// and its index.
const SIDECARS: [&str; 2] = ["-wal", "-shm"];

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

/// Creates the folder if it is missing, and makes it private.
fn prepare_folder(path: &Path) -> Result<()> {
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
    ))
}

/// Takes the lock that says which Phyle owns the store at `path`: the one
/// that keeps its job journal. The lock is `<file>.lock` beside it, held
/// while the returned file stays open and let go when the process ends,
/// however it ends. `None` when another Phyle holds it.
pub(super) fn claim(path: &Path) -> Result<Option<File>> {
    prepare_folder(path)?;
    let lock = with_suffix(path, ".lock");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(FILE_MODE)
        .open(&lock)
        .map_err(failed("Unable to open the app store's lock", &lock))?;

    // SAFETY: flock only reads the descriptor, which `file` keeps open.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
        return Ok(Some(file));
    }
    let error = io::Error::last_os_error();
    if error.kind() == io::ErrorKind::WouldBlock {
        Ok(None)
    } else {
        Err(failed("Unable to lock the app store", &lock)(error))
    }
}

/// Where Phyle writes what went wrong that it can't show: `<folder>/phyle.log`.
pub(super) fn log_file(path: &Path) -> PathBuf {
    path.with_file_name("phyle.log")
}

/// Where the Phyle that owns the store at `path` listens for another one
/// starting: `<folder>/phyle.sock`, in the private data folder.
pub(super) fn handoff_socket(path: &Path) -> PathBuf {
    path.with_file_name("phyle.sock")
}

/// Creates the folder and an empty file if they are missing, and makes both
/// private before SQLite opens the file.
pub(super) fn prepare(path: &Path) -> Result<()> {
    prepare_folder(path)?;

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

/// Makes the file and its sidecars private again, after SQLite may have
/// created or recreated them.
pub(super) fn lock_down(path: &Path) -> Result<()> {
    fs::set_permissions(path, Permissions::from_mode(FILE_MODE))
        .map_err(failed("Unable to secure app store permissions", path))?;
    for sidecar in sidecars(path) {
        match fs::set_permissions(&sidecar, Permissions::from_mode(FILE_MODE)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(failed("Unable to secure app store permissions", &sidecar)(
                    error,
                ));
            }
            _ => {}
        }
    }
    Ok(())
}

/// The sidecar files' paths: `<file>-wal` and `<file>-shm`.
fn sidecars(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    SIDECARS.iter().map(move |suffix| with_suffix(path, suffix))
}

/// `path` with `suffix` added to its file name.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Moves the file at `path` to `<name>.old` beside it, or to `<name>.old.2`
/// and on when that is taken, and returns where it went. Its sidecars go
/// with it, so the kept file keeps the commits still in its log.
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
    for (sidecar, kept_sidecar) in sidecars(path).zip(sidecars(&kept)) {
        match fs::rename(&sidecar, &kept_sidecar) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(failed(
                    "Unable to set aside the earlier app store",
                    &sidecar,
                )(error));
            }
            _ => {}
        }
    }
    Ok(kept)
}

/// Words an I/O failure at `path` as a database error "{action}: {error}".
fn failed<'a>(action: &'a str, path: &'a Path) -> impl FnOnce(io::Error) -> Error + 'a {
    move |error| Error::new(ErrorKind::Db, format!("{action}: {error}")).at(path.to_string_lossy())
}
