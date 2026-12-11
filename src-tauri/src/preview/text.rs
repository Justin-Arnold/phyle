//! Text previews: the start of a local or remote text file, or of a file
//! inside an archive, up to a byte limit between 4 KiB and 512 KiB (96 KiB
//! unless asked otherwise).

use std::fs;
use std::io::Read;

use serde::Serialize;

use crate::archive::ArchiveRef;
use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::provider::{self, Role};
use crate::remote::{RemoteRef, Remotes};
use crate::search::{local_root, looks_binary};

const DEFAULT_LIMIT: usize = 96 * 1024;

/// The start of a text file.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PreviewText {
    pub text: String,
    /// Whether the file goes on past `text`.
    pub truncated: bool,
    pub bytes_read: usize,
}

impl PreviewText {
    /// `bytes` as text, invalid UTF-8 replaced, or a [`ErrorKind::Binary`]
    /// error naming `path` when they look binary.
    fn from_bytes(bytes: &[u8], truncated: bool, path: &str) -> Result<Self> {
        if looks_binary(bytes) {
            return Err(Error::new(ErrorKind::Binary, "This file appears to be binary.").at(path));
        }

        Ok(Self {
            text: String::from_utf8_lossy(bytes).into_owned(),
            truncated,
            bytes_read: bytes.len(),
        })
    }
}

/// Up to `max_bytes` (96 KiB by default) of a text file. A file that looks
/// binary has no text preview.
pub async fn text(
    remotes: &Remotes,
    path: String,
    max_bytes: Option<usize>,
) -> Result<PreviewText> {
    let requested = max_bytes.unwrap_or(DEFAULT_LIMIT);

    if let Some(remote) = RemoteRef::parse(&path) {
        let head = provider::open_remote(remotes, remote, Role::Browse)
            .await?
            .read_head(limit(requested) as u64)
            .await?;
        return PreviewText::from_bytes(&head.bytes, head.truncated, &path);
    }

    if let Some(entry) = ArchiveRef::parse(&path) {
        let limit = limit(requested) as u64;
        let (bytes, truncated) = jobs::blocking(move || entry.read_head(limit)).await?;
        return PreviewText::from_bytes(&bytes, truncated, &path);
    }

    jobs::blocking(move || read_local(&path, requested)).await
}

fn limit(requested: usize) -> usize {
    requested.clamp(4 * 1024, 512 * 1024)
}

/// The preview of a local file: no more of it than the limit is read.
/// Remote paths are refused as search roots are.
fn read_local(path: &str, max_bytes: usize) -> Result<PreviewText> {
    let path = local_root(path)?;
    let label = path.to_string_lossy().into_owned();
    let metadata = fs::metadata(&path)
        .map_err(|error| Error::io("Unable to read text preview metadata", &path, error))?;

    if !metadata.is_file() {
        return Err(Error::new(
            ErrorKind::NotAFile,
            "Text preview is available for files only.",
        )
        .at(label));
    }

    let limit = limit(max_bytes);
    let mut bytes = Vec::new();
    fs::File::open(&path)
        .and_then(|file| file.take(limit as u64 + 1).read_to_end(&mut bytes))
        .map_err(|error| Error::io("Unable to read text preview", &path, error))?;
    let truncated = bytes.len() > limit;
    bytes.truncate(limit);

    PreviewText::from_bytes(&bytes, truncated, &label)
}

#[cfg(test)]
mod tests;
