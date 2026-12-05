//! What the media server says a file is: its content type, from the video and
//! audio table search shares (no image types), and the extension shown at the
//! end of its URL.

use std::ffi::OsStr;
use std::path::Path;

use crate::search::media_mime;

/// The content type of `path`, by its extension in any case.
pub(super) fn content_type(path: &Path) -> &'static str {
    extension(path)
        .as_deref()
        .and_then(media_mime)
        .unwrap_or("application/octet-stream")
}

/// `.ext` for a short alphanumeric extension, so the webview can tell the
/// format from the URL; nothing for any other.
pub(super) fn url_suffix(path: &Path) -> String {
    extension(path)
        .filter(|extension| {
            !extension.is_empty()
                && extension.len() <= 12
                && extension.chars().all(|ch| ch.is_ascii_alphanumeric())
        })
        .map(|extension| format!(".{extension}"))
        .unwrap_or_default()
}

fn extension(path: &Path) -> Option<String> {
    path.extension()
        .and_then(OsStr::to_str)
        .map(str::to_ascii_lowercase)
}

#[cfg(test)]
mod tests;
