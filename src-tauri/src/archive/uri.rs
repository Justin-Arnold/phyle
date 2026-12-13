//! The `archive://<percent-encoded file>!/<inner path>` URIs that name
//! entries inside archives.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};

use super::entry::tidy;
use super::ArchiveRef;

const SCHEME: &str = "archive://";
const SEPARATOR: &str = "!/";

/// The bytes of the archive file's path written as they are; every other
/// byte is escaped.
const PLAIN: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'~')
    .remove(b'/');

/// Reads a URI. A bad escape in the file part, a `..` in the inner path or a
/// blank file part makes it no archive entry at all. The inner path is taken
/// as written, not percent-decoded.
pub(super) fn parse(uri: &str) -> Option<ArchiveRef> {
    let (file, inner) = uri.strip_prefix(SCHEME)?.split_once(SEPARATOR)?;
    let file = decode(file)?;
    let inner = tidy(inner)?;

    if file.trim().is_empty() {
        return None;
    }

    Some(ArchiveRef {
        file: PathBuf::from(file),
        inner,
    })
}

/// The URI of `inner` inside `file`. An inner path that climbs out with `..`
/// is written as it is, which [`ArchiveRef::parse`] refuses, rather than
/// taken for the archive's root.
pub(super) fn compose(file: &Path, inner: &str) -> String {
    let inner = tidy(inner).unwrap_or_else(|| inner.to_string());
    let file = utf8_percent_encode(&file.to_string_lossy(), PLAIN).to_string();

    format!("{SCHEME}{file}{SEPARATOR}{inner}")
}

/// Decodes `%xx` escapes. A `%` without two hex digits after it, or bytes
/// that are not UTF-8, give `None`.
pub(super) fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let escapes_whole = bytes
        .iter()
        .enumerate()
        .filter(|(_, byte)| **byte == b'%')
        .all(|(index, _)| {
            bytes
                .get(index + 1..index + 3)
                .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
        });

    if !escapes_whole {
        return None;
    }

    percent_decode_str(text)
        .decode_utf8()
        .ok()
        .map(Cow::into_owned)
}
