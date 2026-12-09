//! What a hit is: the [`Kind`] of entry, and the [`Category`] the UI files it
//! under, told from its name. The video and audio table also gives the media
//! server its content types.

use std::fs::Metadata;

use serde::{Deserialize, Serialize};

use crate::model::EntryKind;

/// The kind of entry a hit is. The variants are declared in the order of
/// their wire names, which is how hits of equal score are ordered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, specta::Type)]
#[serde(rename_all = "lowercase")]
// The bindings call it `HitKind`; JSON never carries a type's own name.
#[serde(rename = "HitKind")]
pub enum Kind {
    Directory,
    File,
    Other,
    Symlink,
}

impl Kind {
    /// The kind of a local entry. A symlink that is not followed is a
    /// symlink; a followed one is what it points to, or still a symlink when
    /// it points nowhere.
    pub(crate) fn local(metadata: &Metadata, is_symlink: bool, follow_links: bool) -> Self {
        if is_symlink && !follow_links {
            Self::Symlink
        } else if metadata.is_dir() {
            Self::Directory
        } else if metadata.is_file() {
            Self::File
        } else if is_symlink {
            Self::Symlink
        } else {
            Self::Other
        }
    }
}

impl From<EntryKind> for Kind {
    fn from(kind: EntryKind) -> Self {
        match kind {
            EntryKind::Directory => Self::Directory,
            EntryKind::File => Self::File,
            EntryKind::Symlink => Self::Symlink,
            EntryKind::Other => Self::Other,
        }
    }
}

/// The group the UI files a hit under, and filters by.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, Eq, Hash, PartialEq, specta::Type)]
pub enum Category {
    #[serde(rename = "directory", alias = "folder")]
    Directory,
    #[serde(rename = "archive")]
    Archive,
    #[serde(rename = "image")]
    Image,
    #[serde(rename = "video")]
    Video,
    #[serde(rename = "audio")]
    Audio,
    #[serde(rename = "config")]
    Config,
    #[serde(rename = "code")]
    Code,
    #[serde(rename = "spreadsheet")]
    Spreadsheet,
    #[serde(rename = "presentation")]
    Presentation,
    #[serde(rename = "document")]
    Document,
    #[serde(rename = "file", alias = "other")]
    File,
}

impl Category {
    /// The category of an entry called `name`. Folders are folders whatever
    /// their name; anything else goes by its name's ending, case ignored.
    pub fn of(name: &str, kind: Kind) -> Self {
        if kind == Kind::Directory {
            return Self::Directory;
        }

        let name = name.to_ascii_lowercase();

        if PACKED_ENDINGS.iter().any(|suffix| name.ends_with(suffix)) {
            return Self::Archive;
        }

        // None of these names ends in an image or media extension, so
        // checking them first does not take a name from an earlier group.
        if SETTINGS_FILES.contains(&name.as_str()) {
            return Self::Config;
        }

        let Some((_, extension)) = name.rsplit_once('.') else {
            return Self::File;
        };

        if IMAGE.contains(&extension) {
            return Self::Image;
        }

        if let Some(mime) = media_mime(extension) {
            return if mime.starts_with("video/") {
                Self::Video
            } else {
                Self::Audio
            };
        }

        BY_EXTENSION
            .iter()
            .find(|(_, extensions)| extensions.contains(&extension))
            .map_or(Self::File, |(category, _)| *category)
    }
}

/// The content type of a video or audio file with this lowercase extension.
pub(crate) fn media_mime(extension: &str) -> Option<&'static str> {
    MEDIA
        .iter()
        .find(|(known, _)| *known == extension)
        .map(|(_, mime)| *mime)
}

const PACKED_ENDINGS: &[&str] = &[
    ".zip", ".tar", ".tar.gz", ".tgz", ".tar.zst", ".tzst", ".7z",
];

const SETTINGS_FILES: &[&str] = &[
    ".dockerignore",
    ".editorconfig",
    ".env",
    ".gitattributes",
    ".gitignore",
    "dockerfile",
    "makefile",
];

const IMAGE: &[&str] = &[
    "apng", "avif", "bmp", "cur", "gif", "heic", "heif", "ico", "jfif", "jpeg", "jpg", "pjpeg",
    "pjp", "png", "svg", "tif", "tiff", "webp",
];

/// Video and audio extensions and their content types. A `video/` type makes
/// the category video; any other makes it audio.
const MEDIA: &[(&str, &str)] = &[
    ("mp4", "video/mp4"),
    ("m4v", "video/mp4"),
    ("mov", "video/quicktime"),
    ("webm", "video/webm"),
    ("ogv", "video/ogg"),
    ("mpeg", "video/mpeg"),
    ("mpg", "video/mpeg"),
    ("3gp", "video/3gpp"),
    ("3g2", "video/3gpp2"),
    ("avi", "video/x-msvideo"),
    ("mkv", "video/x-matroska"),
    ("mp3", "audio/mpeg"),
    ("m4a", "audio/mp4"),
    ("alac", "audio/mp4"),
    ("aac", "audio/aac"),
    ("wav", "audio/wav"),
    ("flac", "audio/flac"),
    ("oga", "audio/ogg"),
    ("ogg", "audio/ogg"),
    ("opus", "audio/ogg"),
    ("weba", "audio/webm"),
    ("aif", "audio/aiff"),
    ("aiff", "audio/aiff"),
    ("wma", "audio/x-ms-wma"),
];

/// The groups told by extension after images and media, in the order they
/// are tried.
const BY_EXTENSION: &[(Category, &[&str])] = &[
    (
        Category::Config,
        &[
            "cfg",
            "conf",
            "env",
            "gitignore",
            "ini",
            "json",
            "lock",
            "properties",
            "toml",
            "xml",
            "yaml",
            "yml",
        ],
    ),
    (
        Category::Code,
        &[
            "bash", "c", "cc", "cpp", "cs", "css", "go", "h", "hpp", "htm", "html", "java", "js",
            "jsx", "lua", "php", "pl", "py", "rb", "rs", "scss", "sh", "sql", "svelte", "swift",
            "ts", "tsx", "vue", "zsh",
        ],
    ),
    (
        Category::Spreadsheet,
        &["csv", "ods", "numbers", "xls", "xlsx"],
    ),
    (Category::Presentation, &["key", "odp", "ppt", "pptx"]),
    (
        Category::Document,
        &[
            "doc", "docx", "epub", "md", "odt", "pages", "pdf", "rtf", "txt",
        ],
    ),
];

#[cfg(test)]
mod tests;
