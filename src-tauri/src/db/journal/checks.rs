//! What the journal accepts: short plain identifiers, bounded text, a known
//! status, times that are not negative or out of order, and JSON without
//! credentials.

use std::ops::RangeInclusive;

use serde_json::Value;

use super::{JournalEntry, JournalUpdate};
use crate::db::secrets;
use crate::error::{Error, ErrorKind, Result};

const ID_MAX: usize = 160;
const OPERATION_MAX: usize = 96;
const LABEL_MAX: usize = 240;
const DETAIL_MAX: usize = 4096;
/// The most bytes a payload or progress value may take as JSON text.
pub(in crate::db) const JSON_MAX: usize = 256 * 1024;

/// A job's status. The UI sends and receives its lowercase name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::db) enum Status {
    Queued,
    Pending,
    Running,
    Pausing,
    Paused,
    Cancelling,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}

impl Status {
    const ALL: [Self; 10] = [
        Self::Queued,
        Self::Pending,
        Self::Running,
        Self::Pausing,
        Self::Paused,
        Self::Cancelling,
        Self::Completed,
        Self::Failed,
        Self::Cancelled,
        Self::Interrupted,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Pausing => "pausing",
            Self::Paused => "paused",
            Self::Cancelling => "cancelling",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Interrupted => "interrupted",
        }
    }

    pub(in crate::db) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.name() == name)
    }

    /// Whether the job is over, so its entry has a finish time and never
    /// changes again.
    pub(in crate::db) fn is_final(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::Interrupted
        )
    }
}

/// An update that passed every check, with its status parsed and its JSON
/// values already written out as text.
pub(super) struct Checked {
    pub update: JournalUpdate,
    pub status: Status,
    pub payload_text: String,
    pub progress_text: String,
}

impl JournalUpdate {
    /// Trims the text, lowercases the status, and checks every field in turn,
    /// failing on the first that is not accepted.
    pub(super) fn checked(mut self) -> Result<Checked> {
        self.id = identifier(&self.id, "id", ID_MAX)?;
        self.operation = identifier(&self.operation, "operation", OPERATION_MAX)?;
        self.label = bounded(&self.label, "label", 1..=LABEL_MAX)?;
        self.detail = bounded(&self.detail, "detail", 0..=DETAIL_MAX)?;

        if secrets::is_credential_text(&self.label) || secrets::is_credential_text(&self.detail) {
            return Err(refused(
                "Operation journal text must not contain credentials.",
            ));
        }

        self.status = self.status.trim().to_ascii_lowercase();
        let status = Status::parse(&self.status)
            .ok_or_else(|| refused("Operation journal status is not supported."))?;

        for (name, time) in [
            ("createdAt", self.created_at),
            ("updatedAt", self.updated_at),
            ("finishedAt", self.finished_at),
        ] {
            if time.is_some_and(|time| time < 0) {
                return Err(refused(format!(
                    "Operation journal {name} cannot be negative."
                )));
            }
        }

        let payload_text = json_text(&self.payload, "payload")?;
        let progress_text = json_text(&self.progress, "progress")?;
        Ok(Checked {
            update: self,
            status,
            payload_text,
            progress_text,
        })
    }

    /// The entry to store, with its times filled in. It keeps the creation
    /// time already stored, or else the one sent, or else `now`; it is
    /// updated when sent, or `now`; a final status finishes it when sent, or
    /// when updated, and the update time is never before the finish.
    pub(super) fn stamped(
        self,
        status: Status,
        stored: Option<&JournalEntry>,
        now: i64,
    ) -> Result<JournalEntry> {
        let created_at = stored
            .map(|stored| stored.created_at)
            .or(self.created_at)
            .unwrap_or(now);
        let mut updated_at = self.updated_at.unwrap_or(now);

        if updated_at < created_at {
            return Err(refused(
                "Operation journal updatedAt cannot be earlier than createdAt.",
            ));
        }

        let finished_at = status
            .is_final()
            .then(|| self.finished_at.unwrap_or(updated_at));

        if let Some(finished_at) = finished_at {
            if finished_at < created_at {
                return Err(refused(
                    "Operation journal finishedAt cannot be earlier than createdAt.",
                ));
            }
            updated_at = updated_at.max(finished_at);
        }

        Ok(JournalEntry {
            id: self.id,
            operation: self.operation,
            label: self.label,
            detail: self.detail,
            status: self.status,
            payload: self.payload,
            progress: self.progress,
            created_at,
            updated_at,
            finished_at,
        })
    }
}

/// `value` trimmed, if it is 1 to `max` bytes of letters, digits, `-`, `_`,
/// `.` and `:`.
fn identifier(value: &str, name: &str, max: usize) -> Result<String> {
    let value = value.trim();

    if value.is_empty() || value.len() > max {
        return Err(refused(format!(
            "Operation journal {name} must be between 1 and {max} bytes."
        )));
    }

    if !value
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "-_.:".contains(character))
    {
        return Err(refused(format!(
            "Operation journal {name} contains unsupported characters."
        )));
    }

    Ok(value.to_string())
}

/// `value` trimmed, if its length in bytes is within `bytes`.
fn bounded(value: &str, name: &str, bytes: RangeInclusive<usize>) -> Result<String> {
    let value = value.trim();

    if !bytes.contains(&value.len()) {
        return Err(refused(format!(
            "Operation journal {name} is empty or exceeds {} bytes.",
            bytes.end()
        )));
    }

    Ok(value.to_string())
}

/// `value` as JSON text, if it holds no credentials and fits in `JSON_MAX`.
fn json_text(value: &Value, name: &str) -> Result<String> {
    if secrets::json_has_credentials(value) {
        return Err(refused(format!(
            "Operation journal {name} cannot contain credentials or secrets."
        )));
    }

    let text = serde_json::to_string(value).map_err(|error| {
        Error::new(
            ErrorKind::Db,
            format!("Unable to serialize operation journal {name}: {error}"),
        )
    })?;

    if text.len() > JSON_MAX {
        return Err(refused(format!(
            "Operation journal {name} exceeds {JSON_MAX} bytes."
        )));
    }

    Ok(text)
}

fn refused(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidInput, message)
}
