//! File formats shared by normal Open, Open With and virtual files.

use std::ffi::OsStr;
use std::path::Path;

use gio::prelude::*;
use serde::Serialize;

/// MIME type for anything not recognised.
const UNKNOWN_MIME: &str = "application/octet-stream";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileType {
    /// Preferences follow the format. Only unrecognised extensions need a
    /// name-based key. An untyped, extensionless file has no preference.
    pub key: String,
    pub label: String,
    pub mime_type: String,
    pub extension: Option<String>,
}

impl FileType {
    pub fn of_file(path: &Path) -> Self {
        let mime = gio::File::for_path(path)
            .query_info(
                "standard::content-type",
                gio::FileQueryInfoFlags::NONE,
                gio::Cancellable::NONE,
            )
            .ok()
            .and_then(|info| info.content_type());
        match mime.filter(|mime| recognised(mime)) {
            Some(mime) => Self::new(extension_of(path), &mime),
            None => Self::of_name(&path.to_string_lossy()),
        }
    }

    /// Ask the desktop about names without reading a remote or archive member.
    pub fn of_name(path: &str) -> Self {
        let extension = extension_of(Path::new(path));
        let (guess, uncertain) = gio::content_type_guess(Some(path), &[]);
        let mime = if uncertain || !recognised(&guess) {
            extension
                .as_deref()
                .and_then(mime_for)
                .unwrap_or(UNKNOWN_MIME)
        } else {
            &guess
        };
        Self::new(extension, mime)
    }

    /// Parent handlers can be shared even across different formats. A
    /// multi-file operation needs actual type equivalence.
    pub fn matches(&self, other: &Self) -> bool {
        recognised(&self.mime_type)
            && recognised(&other.mime_type)
            && gio::content_type_equals(&self.mime_type, &other.mime_type)
    }

    pub fn preference_key(old: &str) -> String {
        if let Some(ext) = old.strip_prefix("ext:") {
            return Self::of_name(&format!("file.{ext}")).key;
        }
        if let Some(mime) = old.strip_prefix("mime:") {
            return format!("mime:{}", canonical(mime));
        }
        old.to_string()
    }

    fn new(extension: Option<String>, mime: &str) -> Self {
        let mime_type = canonical(mime);
        let key = if mime_type == UNKNOWN_MIME {
            extension
                .as_ref()
                .map(|ext| format!("ext:{ext}"))
                .unwrap_or_default()
        } else {
            format!("mime:{mime_type}")
        };
        let label = if mime_type == UNKNOWN_MIME {
            extension
                .as_ref()
                .map(|ext| format!(".{ext} files"))
                .unwrap_or_else(|| "Unknown file type".into())
        } else {
            gio::content_type_get_description(&mime_type).to_string()
        };
        Self {
            key,
            label,
            mime_type,
            extension,
        }
    }
}

fn recognised(mime: &str) -> bool {
    !matches!(
        mime,
        "application/x-zerosize" | "inode/x-empty" | "application/x-empty"
    ) && !gio::content_type_is_unknown(mime)
}

// Some shared MIME databases only know the older Matroska name.
pub(super) fn canonical(mime: &str) -> String {
    match mime {
        "video/matroska" | "video/x-matroska" => "video/matroska".into(),
        _ => gio::content_type_from_mime_type(mime)
            .map_or_else(|| mime.to_string(), |value| value.to_string()),
    }
}

/// The last extension, trimmed, without dots and lowercased.
fn extension_of(path: &Path) -> Option<String> {
    path.extension()
        .and_then(OsStr::to_str)
        .map(|value| value.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|value| !value.is_empty())
}

/// The MIME type of a lowercase extension, for the common ones.
fn mime_for(extension: &str) -> Option<&'static str> {
    Some(match extension {
        "txt" | "text" => "text/plain",
        "log" => "text/x-log",
        "md" | "markdown" => "text/markdown",
        "csv" => "text/csv",
        "tsv" => "text/tab-separated-values",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "js" | "mjs" | "cjs" => "text/javascript",
        "json" | "map" => "application/json",
        "xml" => "application/xml",
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "ogg" => "audio/ogg",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/x-msvideo",
        "zip" => "application/zip",
        "gz" => "application/gzip",
        "tar" => "application/x-tar",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "rs" => "text/rust",
        "ts" => "application/typescript",
        "yaml" | "yml" => "application/yaml",
        "sh" => "application/x-shellscript",
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
