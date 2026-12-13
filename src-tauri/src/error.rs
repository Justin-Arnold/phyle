//! The one error type every command returns.
//!
//! An [`Error`] reaches the UI as `{ code, message, path, batch }`: `code` is
//! the [`ErrorKind`] as a snake_case string, `message` is the text shown to
//! the user, `path` is the item it concerns, and `batch` (only when present)
//! is the per-item report of a batch operation that did not fully succeed.

use std::path::Path;

use serde::Serialize;

use crate::model::BatchReport;

/// `Result` with [`Error`] as its default error type.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// What went wrong, grouped by meaning. The UI and Rust branch on the kind;
/// the message carries the detail. It reaches the UI as its snake_case name,
/// the same string [`ErrorKind::as_str`] gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// The user cancelled the job.
    Cancelled,
    /// Some items of a batch failed; the batch report says which.
    Partial,
    /// The operating system refused access.
    Denied,
    /// Any other filesystem or I/O failure.
    Io,
    /// Nothing came back for too long, so the operation was given up.
    TimedOut,
    /// The item, program or folder looked for does not exist.
    Missing,
    /// Something already exists where the new item would go.
    Exists,
    /// An existing destination has a type the operation cannot replace.
    TypeConflict,
    /// The operation needs a file and got something else.
    NotAFile,
    /// The operation needs a folder and got something else.
    NotAFolder,
    /// The path is empty, malformed, or refers to a place the operation
    /// refuses to use, such as a folder inside itself.
    InvalidPath,
    /// An argument other than a path was empty, malformed or out of range.
    InvalidInput,
    /// The operation is not available for this location or item.
    Unsupported,
    /// The location can be read but not changed.
    ReadOnly,
    /// A folder links back to one of its own ancestors.
    Cycle,
    /// An archive entry would land outside the extraction folder, or its
    /// name cannot be stored safely.
    UnsafeArchiveEntry,
    /// An archive could not be read as the format it claims to be.
    CorruptArchive,
    /// The archive format is not supported for this operation.
    ArchiveFormat,
    /// The archive is encrypted and needs a password.
    ArchivePassword,
    /// An archive tool finished but no archive was written.
    ArchiveFailed,
    /// A background task stopped before it could return its result.
    TaskJoin,
    /// The app's own database failed.
    Db,
    /// The system keyring could not be used.
    Keyring,
    /// sudo did not accept the password.
    SudoRejected,
    /// sudo needs a password and none was given.
    SudoNeedsPassword,
    /// The user may not use sudo.
    SudoForbidden,
    /// sudo is not installed or cannot run here.
    SudoUnavailable,
    /// A command run through sudo failed.
    SudoFailed,
    /// Output of a command run through sudo could not be parsed.
    SudoOutput,
    /// A remote's settings are incomplete, invalid, or name no known remote.
    RemoteConfig,
    /// Reading a remote item's metadata failed.
    RemoteStatFailed,
    /// Deleting a remote item failed.
    RemoteDeleteFailed,
    /// Any other remote operation failed.
    RemoteFailed,
    /// A server refused the login: a wrong password, or no access to the
    /// share or folder.
    RemoteLoginRefused,
    /// The server asks for more to sign in, such as a second-factor code,
    /// and nobody was there to answer.
    RemoteSignInNeeded,
    /// A server could not be reached, or did not answer in time.
    RemoteUnreachable,
    /// The server's key isn't on record; the user can trust it and connect
    /// again.
    RemoteHostKeyUnknown,
    /// The server's key differs from the one on record, or is revoked, so
    /// the connection was refused.
    RemoteHostKeyChanged,
    /// A remote with that id is already saved.
    RemoteExists,
    /// A job on the remote is running or waiting, so its connection can't
    /// change or it can't be removed yet.
    RemoteBusy,
    /// The encrypted drive did not accept the password.
    UnlockRejected,
    /// Mounting, unlocking or ejecting a drive failed.
    Drive,
    /// Opening an item with an app failed.
    Launch,
    /// No app on the desktop opens this kind of file.
    NoDefaultApp,
    /// A custom tool or editor command could not be run.
    Tool,
    /// No terminal could be started.
    TerminalUnavailable,
    /// The search pattern is not a valid regular expression.
    SearchPattern,
    /// The system clipboard could not be used.
    Clipboard,
    /// Folder watching could not be set up.
    Watch,
    /// The local media server could not serve the file.
    MediaServer,
    /// The file looks binary, so it has no text preview.
    Binary,
    /// The file is too large to preview inline.
    TooLarge,
    /// Moving to, listing or restoring from the Trash failed.
    Trash,
}

impl ErrorKind {
    /// The wire name sent to the UI as `code`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cancelled => "cancelled",
            Self::Partial => "partial",
            Self::Denied => "denied",
            Self::Io => "io",
            Self::TimedOut => "timed_out",
            Self::Missing => "missing",
            Self::Exists => "exists",
            Self::TypeConflict => "type_conflict",
            Self::NotAFile => "not_a_file",
            Self::NotAFolder => "not_a_folder",
            Self::InvalidPath => "invalid_path",
            Self::InvalidInput => "invalid_input",
            Self::Unsupported => "unsupported",
            Self::ReadOnly => "read_only",
            Self::Cycle => "cycle",
            Self::UnsafeArchiveEntry => "unsafe_archive_entry",
            Self::CorruptArchive => "corrupt_archive",
            Self::ArchiveFormat => "archive_format",
            Self::ArchivePassword => "archive_password",
            Self::ArchiveFailed => "archive_failed",
            Self::TaskJoin => "task_join",
            Self::Db => "db",
            Self::Keyring => "keyring",
            Self::SudoRejected => "sudo_rejected",
            Self::SudoNeedsPassword => "sudo_needs_password",
            Self::SudoForbidden => "sudo_forbidden",
            Self::SudoUnavailable => "sudo_unavailable",
            Self::SudoFailed => "sudo_failed",
            Self::SudoOutput => "sudo_output",
            Self::RemoteConfig => "remote_config",
            Self::RemoteStatFailed => "remote_stat_failed",
            Self::RemoteDeleteFailed => "remote_delete_failed",
            Self::RemoteFailed => "remote_failed",
            Self::RemoteLoginRefused => "remote_login_refused",
            Self::RemoteSignInNeeded => "remote_sign_in_needed",
            Self::RemoteUnreachable => "remote_unreachable",
            Self::RemoteHostKeyUnknown => "remote_host_key_unknown",
            Self::RemoteHostKeyChanged => "remote_host_key_changed",
            Self::RemoteExists => "remote_exists",
            Self::RemoteBusy => "remote_busy",
            Self::UnlockRejected => "unlock_rejected",
            Self::Drive => "drive",
            Self::Launch => "launch",
            Self::NoDefaultApp => "no_default_app",
            Self::Tool => "tool",
            Self::TerminalUnavailable => "terminal_unavailable",
            Self::SearchPattern => "search_pattern",
            Self::Clipboard => "clipboard",
            Self::Watch => "watch",
            Self::MediaServer => "media_server",
            Self::Binary => "binary",
            Self::TooLarge => "too_large",
            Self::Trash => "trash",
        }
    }
}

impl std::fmt::Display for ErrorKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Serialize, specta::Type)]
// The bindings call it `CommandError`; JSON never carries a type's own name.
#[serde(rename = "CommandError")]
pub struct Error {
    #[serde(rename = "code")]
    pub kind: ErrorKind,
    pub message: String,
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<BatchReport>,
}

impl Error {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            path: None,
            batch: None,
        }
    }

    /// Names the item the error concerns.
    pub fn at(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Names the item the error concerns, when there is one.
    pub fn with_path(mut self, path: Option<String>) -> Self {
        self.path = path;
        self
    }

    pub fn with_batch(mut self, batch: BatchReport) -> Self {
        self.batch = Some(batch);
        self
    }

    /// An I/O failure at `path`, worded "{action}: {error}". A permission
    /// error becomes [`ErrorKind::Denied`]; anything else [`ErrorKind::Io`].
    pub fn io(action: &str, path: &Path, error: std::io::Error) -> Self {
        let kind = if error.kind() == std::io::ErrorKind::PermissionDenied {
            ErrorKind::Denied
        } else {
            ErrorKind::Io
        };

        Self::new(kind, format!("{action}: {error}")).at(path.to_string_lossy())
    }

    /// An empty or unusable path.
    pub fn bad_path(path: &str) -> Self {
        Self::new(ErrorKind::InvalidPath, "Path is empty or invalid.").at(path)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

#[cfg(test)]
mod tests {
    use specta::datatype::{DataType, Reference};

    use super::*;

    #[test]
    fn an_error_serializes_its_kind_as_code_and_skips_a_missing_batch() {
        let value = serde_json::to_value(
            Error::new(
                ErrorKind::SudoRejected,
                "The sudo password was not accepted.",
            )
            .at("/etc/hosts"),
        )
        .expect("serializes");

        assert_eq!(
            value,
            serde_json::json!({
                "code": "sudo_rejected",
                "message": "The sudo password was not accepted.",
                "path": "/etc/hosts",
            })
        );
    }

    #[test]
    fn an_error_without_a_path_sends_a_null_path() {
        let value = serde_json::to_value(Error::new(ErrorKind::Io, "failed")).expect("serializes");

        assert_eq!(value["code"], "io");
        assert!(value["path"].is_null());
        assert!(value.get("batch").is_none());
    }

    /// Every kind, in declaration order. The test below checks this list
    /// against the enum itself, so a new kind can't be left out.
    const ALL_KINDS: [ErrorKind; 53] = [
        ErrorKind::Cancelled,
        ErrorKind::Partial,
        ErrorKind::Denied,
        ErrorKind::Io,
        ErrorKind::TimedOut,
        ErrorKind::Missing,
        ErrorKind::Exists,
        ErrorKind::TypeConflict,
        ErrorKind::NotAFile,
        ErrorKind::NotAFolder,
        ErrorKind::InvalidPath,
        ErrorKind::InvalidInput,
        ErrorKind::Unsupported,
        ErrorKind::ReadOnly,
        ErrorKind::Cycle,
        ErrorKind::UnsafeArchiveEntry,
        ErrorKind::CorruptArchive,
        ErrorKind::ArchiveFormat,
        ErrorKind::ArchivePassword,
        ErrorKind::ArchiveFailed,
        ErrorKind::TaskJoin,
        ErrorKind::Db,
        ErrorKind::Keyring,
        ErrorKind::SudoRejected,
        ErrorKind::SudoNeedsPassword,
        ErrorKind::SudoForbidden,
        ErrorKind::SudoUnavailable,
        ErrorKind::SudoFailed,
        ErrorKind::SudoOutput,
        ErrorKind::RemoteConfig,
        ErrorKind::RemoteStatFailed,
        ErrorKind::RemoteDeleteFailed,
        ErrorKind::RemoteFailed,
        ErrorKind::RemoteLoginRefused,
        ErrorKind::RemoteSignInNeeded,
        ErrorKind::RemoteUnreachable,
        ErrorKind::RemoteHostKeyUnknown,
        ErrorKind::RemoteHostKeyChanged,
        ErrorKind::RemoteExists,
        ErrorKind::RemoteBusy,
        ErrorKind::UnlockRejected,
        ErrorKind::Drive,
        ErrorKind::Launch,
        ErrorKind::NoDefaultApp,
        ErrorKind::Tool,
        ErrorKind::TerminalUnavailable,
        ErrorKind::SearchPattern,
        ErrorKind::Clipboard,
        ErrorKind::Watch,
        ErrorKind::MediaServer,
        ErrorKind::Binary,
        ErrorKind::TooLarge,
        ErrorKind::Trash,
    ];

    #[test]
    fn every_kind_serializes_to_the_code_as_str_gives() {
        let mut types = specta::Types::default();
        let declared: Vec<String> = match <ErrorKind as specta::Type>::definition(&mut types) {
            DataType::Reference(Reference::Named(reference)) => {
                match types.get(&reference).and_then(|named| named.ty.as_ref()) {
                    Some(DataType::Enum(kinds)) => kinds
                        .variants
                        .iter()
                        .map(|(name, _)| name.to_string())
                        .collect(),
                    other => panic!("ErrorKind is not an enum: {other:?}"),
                }
            }
            other => panic!("ErrorKind is not a named type: {other:?}"),
        };
        let listed: Vec<String> = ALL_KINDS.iter().map(|kind| format!("{kind:?}")).collect();
        assert_eq!(listed, declared);

        for kind in ALL_KINDS {
            assert_eq!(
                serde_json::to_value(kind).expect("serializes"),
                serde_json::Value::from(kind.as_str()),
                "{kind:?}"
            );
        }
    }
}
