//! Phyle errors from zip, 7z and I/O failures, and the archive errors raised
//! in more than one place.

use std::borrow::Cow;
use std::fmt;
use std::io;
use std::path::Path;

use sevenz_rust2::Error as SevenZError;
use zip::result::ZipError;

use super::{ArchiveRef, PackFormat};
use crate::error::{Error, ErrorKind};

/// What a counting reader fails with once the job is cancelled; [`from_io`]
/// turns it back into a cancelled error. It's an error of its own kind, not
/// `Interrupted`, which `io::copy` (and so the tar writer) retries forever.
#[derive(Debug)]
struct Cancel;

impl fmt::Display for Cancel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the job was cancelled")
    }
}

impl std::error::Error for Cancel {}

/// The I/O error a counting reader fails with once the job is cancelled.
pub(super) fn cancel_signal() -> io::Error {
    io::Error::other(Cancel)
}

/// Whether `error` is, or wraps, [`cancel_signal`]'s error.
pub(super) fn is_cancel(error: &io::Error) -> bool {
    let mut current: Option<&(dyn std::error::Error + 'static)> =
        error.get_ref().map(|inner| inner as _);
    while let Some(inner) = current {
        if inner.is::<Cancel>() {
            return true;
        }
        current = match inner.downcast_ref::<io::Error>() {
            Some(wrapped) => wrapped.get_ref().map(|inner| inner as _),
            None => inner.source(),
        };
    }
    false
}

/// The message of the error a 7z callback hands the library to stop it.
const SEVENZ_STOP: &str = "7z extraction failed";

pub(super) fn cancelled(path: Option<&Path>) -> Error {
    Error::new(ErrorKind::Cancelled, "The file operation was cancelled.")
        .with_path(path.map(|path| path.to_string_lossy().into_owned()))
}

/// An I/O failure while `action`, or the cancelling that caused it.
pub(super) fn from_io(action: &str, path: &Path, error: io::Error) -> Error {
    if is_cancel(&error) {
        return cancelled(Some(path));
    }

    Error::io(action, path, error)
}

pub(super) fn from_zip(action: &str, path: &Path, error: ZipError) -> Error {
    match error {
        ZipError::Io(error) => from_io(action, path, error),
        _ => Error::new(ErrorKind::CorruptArchive, format!("{action}: {error}"))
            .at(path.to_string_lossy().into_owned()),
    }
}

pub(super) fn from_sevenz(action: &str, path: &Path, error: SevenZError) -> Error {
    let detail = error.to_string();

    match error {
        SevenZError::Io(error, _) | SevenZError::FileOpen(error, _) => from_io(action, path, error),
        SevenZError::PasswordRequired | SevenZError::MaybeBadPassword(_) => Error::new(
            ErrorKind::ArchivePassword,
            format!("{action}: a password is required for this 7z archive."),
        )
        .at(path.to_string_lossy().into_owned()),
        _ => Error::new(ErrorKind::CorruptArchive, format!("{action}: {detail}"))
            .at(path.to_string_lossy().into_owned()),
    }
}

/// What a 7z callback returns to stop the library after an error of its
/// own, which the caller keeps aside and reports instead.
pub(super) fn sevenz_stop() -> SevenZError {
    SevenZError::Io(io::Error::other(SEVENZ_STOP), Cow::Borrowed(SEVENZ_STOP))
}

/// An entry whose stored name is absolute or climbs out with `..`.
pub(super) fn unsafe_entry(format: PackFormat, name: &str) -> Error {
    let message = match format {
        PackFormat::Zip => "The zip archive contains an unsafe path.",
        PackFormat::SevenZ => "The 7z archive contains an unsafe path.",
        PackFormat::Tar | PackFormat::TarGz | PackFormat::TarZst => {
            "The archive contains an unsafe path."
        }
    };

    Error::new(ErrorKind::UnsafeArchiveEntry, message).at(name.to_string())
}

pub(super) fn link_entry(path: &str) -> Error {
    Error::new(
        ErrorKind::Unsupported,
        "Archive entries that create symbolic links are not supported.",
    )
    .at(path.to_string())
}

pub(super) fn odd_entry(path: &str) -> Error {
    Error::new(
        ErrorKind::Unsupported,
        "This archive entry type is not supported for extraction.",
    )
    .at(path.to_string())
}

pub(super) fn missing(at: &ArchiveRef) -> Error {
    Error::new(ErrorKind::Missing, "The archive entry could not be found.").at(at.uri())
}

pub(super) fn not_browsable(file: &Path) -> Error {
    Error::new(
        ErrorKind::ArchiveFormat,
        "This archive format is not supported for browsing.",
    )
    .at(file.to_string_lossy().into_owned())
}
