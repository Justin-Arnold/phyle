//! The clipboard's text formats for files: `text/uri-list`, one `file://`
//! URI per line, and GNOME's, the same after a `copy` or `cut` line.

use std::path::Path;

use crate::error::{Error, ErrorKind, Result};

use super::{ClipboardFiles, Mode};

impl Mode {
    /// The first line of a GNOME payload.
    fn gnome_action(self) -> &'static str {
        match self {
            Self::Copy => "copy",
            Self::Move => "cut",
        }
    }
}

/// `paths` as a `text/uri-list`.
pub fn uri_list(paths: &[String]) -> Result<String> {
    Ok(file_uris(paths)?.join("\n"))
}

/// `paths` as a GNOME file payload for `mode`.
pub fn gnome_payload(mode: Mode, paths: &[String]) -> Result<String> {
    let mut lines = vec![mode.gnome_action().to_string()];
    lines.extend(file_uris(paths)?);
    Ok(lines.join("\n"))
}

fn file_uris(paths: &[String]) -> Result<Vec<String>> {
    paths
        .iter()
        .map(|path| {
            url::Url::from_file_path(Path::new(path))
                .map(|url| url.to_string())
                .map_err(|_| {
                    Error::new(
                        ErrorKind::InvalidPath,
                        "Unable to convert path to a file URI.",
                    )
                    .at(path.as_str())
                })
        })
        .collect()
}

/// The local paths in a `text/uri-list`, each once. Blank lines, comments
/// and URIs that aren't local files are skipped.
pub fn read_uri_list(text: &str) -> Vec<String> {
    unique(
        text.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter_map(local_path),
    )
}

/// A GNOME file payload: `copy` or `cut`, then file URIs. `None` when the
/// action is unknown or no line is a local file URI.
pub fn read_gnome_payload(text: &str) -> Option<ClipboardFiles> {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .peekable();
    // Nautilus puts its format's name on a line of its own first, when the
    // payload is offered as plain text.
    lines.next_if_eq(&"x-special/nautilus-clipboard");
    let mode = match lines.next()? {
        "copy" => Mode::Copy,
        "cut" => Mode::Move,
        _ => return None,
    };
    let paths = unique(lines.filter_map(local_path));

    (!paths.is_empty()).then_some(ClipboardFiles { mode, paths })
}

/// The local path of a `file://` URI, percent escapes decoded.
pub fn local_path(uri: &str) -> Option<String> {
    if !uri.starts_with("file://") {
        return None;
    }

    url::Url::parse(uri)
        .ok()?
        .to_file_path()
        .ok()?
        .into_os_string()
        .into_string()
        .ok()
}

/// `paths` without repeats, in first-seen order.
fn unique(paths: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut unique: Vec<String> = Vec::new();

    for path in paths {
        if !unique.contains(&path) {
            unique.push(path);
        }
    }

    unique
}
