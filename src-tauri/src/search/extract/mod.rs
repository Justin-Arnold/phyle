//! Text pulled out of documents so their contents can be searched: PDF, and
//! the zipped XML of Office Open XML and OpenDocument files. Anything else is
//! searched as it is, unless it looks binary.

mod office;
mod xml;

use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::Path;

use super::looks_binary;

/// A document format whose text is extracted rather than read as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Pdf,
    Word,
    Excel,
    PowerPoint,
    OpenDocument,
}

impl Format {
    /// The format of files with this lowercase extension.
    pub(crate) fn of(extension: &str) -> Option<Self> {
        Some(match extension {
            "pdf" => Self::Pdf,
            "docx" | "docm" | "dotx" | "dotm" => Self::Word,
            "xlsx" | "xlsm" | "xltx" | "xltm" => Self::Excel,
            "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" => Self::PowerPoint,
            "odt" | "ods" | "odp" => Self::OpenDocument,
            _ => return None,
        })
    }

    /// The format of `path`, by its extension in any case.
    pub(crate) fn from_path(path: &Path) -> Option<Self> {
        path.extension()
            .and_then(OsStr::to_str)
            .map(str::to_ascii_lowercase)
            .as_deref()
            .and_then(Self::of)
    }

    /// The text of a document in this format, or `None` when it can't be
    /// read or holds no text.
    pub(crate) fn text(self, bytes: &[u8]) -> Option<String> {
        match self {
            Self::Pdf => pdf_text(bytes),
            zipped => office::text(bytes, zipped),
        }
    }
}

/// What a content search reads of the file at `path`: a document's extracted
/// text, or the bytes themselves as UTF-8 unless they look binary.
pub(crate) fn searchable_text<'a>(path: &Path, bytes: &'a [u8]) -> Option<Cow<'a, str>> {
    match Format::from_path(path) {
        Some(format) => format.text(bytes).map(Cow::Owned),
        None if looks_binary(bytes) => None,
        None => Some(String::from_utf8_lossy(bytes)),
    }
}

/// The PDF's text. The extractor can panic on a malformed file; that counts
/// as no text.
fn pdf_text(bytes: &[u8]) -> Option<String> {
    let text = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes))
        .ok()?
        .ok()?;
    non_blank(text)
}

fn non_blank(text: String) -> Option<String> {
    (!text.trim().is_empty()).then_some(text)
}

#[cfg(test)]
mod tests;
