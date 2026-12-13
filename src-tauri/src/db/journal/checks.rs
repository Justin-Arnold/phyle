//! What the journal accepts. A line the interface logs must have a plain
//! operation name, bounded text and no credentials, or it is refused. What
//! the backend writes is built from its own data, and is fitted instead:
//! text that looks like a credential is replaced, and long text cut.

use std::ops::RangeInclusive;

use super::LogLine;
use crate::db::secrets;
use crate::error::{Error, ErrorKind, Result};

const OPERATION_MAX: usize = 96;
pub(super) const LABEL_MAX: usize = 240;
pub(super) const DETAIL_MAX: usize = 4096;
const PATH_MAX: usize = 4096;

/// A job's status, by its lowercase name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Status {
    Queued,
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
    const ALL: [Self; 9] = [
        Self::Queued,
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

    pub(super) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.name() == name)
    }

    /// Whether the job is over, so its entry has a finish time.
    pub(super) fn is_final(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Failed | Self::Cancelled | Self::Interrupted
        )
    }
}

impl LogLine {
    /// The line trimmed, if every field is accepted; the first that isn't
    /// is the error.
    pub(super) fn checked(mut self) -> Result<Self> {
        self.operation = identifier(&self.operation, "operation", OPERATION_MAX)?;
        self.label = bounded(&self.label, "label", 1..=LABEL_MAX)?;
        self.detail = bounded(&self.detail, "detail", 0..=DETAIL_MAX)?;
        self.path = match self.path.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(path) => Some(bounded(path, "path", 1..=PATH_MAX)?),
        };

        let texts = [Some(&self.label), Some(&self.detail), self.path.as_ref()];
        if texts
            .into_iter()
            .flatten()
            .any(|text| secrets::is_credential_text(text))
        {
            return Err(refused(
                "Operation journal text must not contain credentials.",
            ));
        }
        Ok(self)
    }
}

/// `text` trimmed and cut to `max` bytes, or `fallback` when it looks like
/// a credential.
pub(super) fn fitted(text: &str, fallback: &str, max: usize) -> String {
    let text = text.trim();
    let text = if secrets::is_credential_text(text) {
        fallback
    } else {
        text
    };
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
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

fn refused(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::InvalidInput, message)
}
