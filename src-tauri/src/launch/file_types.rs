//! File types as the open-with dialog groups them: by extension when there
//! is one, else by MIME type, which comes from xdg-mime or the extension.

use std::ffi::OsStr;
use std::path::Path;

use serde::Serialize;

use super::xdg;

/// MIME type for anything not recognised.
const UNKNOWN_MIME: &str = "application/octet-stream";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FileType {
    /// What a remembered app is stored under: `ext:<extension>` or
    /// `mime:<type>`.
    pub key: String,
    pub label: String,
    pub mime_type: String,
    pub extension: Option<String>,
}

impl FileType {
    /// A local file's type: what xdg-mime says, else what its extension
    /// says.
    pub fn of_file(path: &Path) -> Self {
        let extension = extension_of(path);
        let mime_type = xdg::mime_type_of(path)
            .or_else(|| extension.as_deref().and_then(mime_for).map(str::to_string));
        Self::new(extension, mime_type)
    }

    /// The type of a file known only by its name, such as a remote one.
    pub fn of_name(path: &str) -> Self {
        let extension = extension_of(Path::new(path));
        let mime_type = extension.as_deref().and_then(mime_for).map(str::to_string);
        Self::new(extension, mime_type)
    }

    fn new(extension: Option<String>, mime_type: Option<String>) -> Self {
        let mime_type = mime_type.unwrap_or_else(|| UNKNOWN_MIME.to_string());
        let (key, label) = match &extension {
            Some(extension) => (format!("ext:{extension}"), format!(".{extension} files")),
            None => (format!("mime:{mime_type}"), mime_type.clone()),
        };

        Self {
            key,
            label,
            mime_type,
            extension,
        }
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
        "txt" | "text" | "log" | "md" | "markdown" | "csv" | "tsv" => "text/plain",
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
        // Source code and config, which any text editor opens.
        "rs" | "go" | "py" | "rb" | "php" | "java" | "kt" | "swift" | "c" | "h" | "cpp" | "hpp"
        | "ts" | "tsx" | "jsx" | "vue" | "svelte" | "sql" | "sh" | "zsh" | "bash" | "toml"
        | "yaml" | "yml" => "text/plain",
        _ => return None,
    })
}

#[cfg(test)]
mod tests;
