//! Text from the XML parts of an Office Open XML or OpenDocument zip. Only the
//! parts that hold a document's words are read, each up to 8 MiB.

use std::io::{Cursor, Read};

use zip::ZipArchive;

use super::xml::TextSink;
use super::{non_blank, Format};

/// Parts bigger than this are skipped.
const PART_MAX: u64 = 8 * 1024 * 1024;

/// The text of the zipped document `bytes`, read as `format`.
pub(super) fn text(bytes: &[u8], format: Format) -> Option<String> {
    let mut zip = ZipArchive::new(Cursor::new(bytes)).ok()?;
    let mut sink = TextSink::default();

    for index in 0..zip.len() {
        if sink.is_full() {
            break;
        }

        let Ok(part) = zip.by_index(index) else {
            continue;
        };
        let name = part.name().to_ascii_lowercase();

        if name.ends_with('/') || !format.reads_part(&name) || part.size() > PART_MAX {
            continue;
        }

        let mut xml = Vec::with_capacity(part.size().min(PART_MAX) as usize);

        if part.take(PART_MAX + 1).read_to_end(&mut xml).is_err() || xml.len() as u64 > PART_MAX {
            continue;
        }

        sink.collect_xml(&String::from_utf8_lossy(&xml));
    }

    non_blank(sink.into_string())
}

impl Format {
    /// Whether the part `name` (lowercase) of a document in this format holds
    /// its words: the body, notes and comments, never styles or settings.
    pub(super) fn reads_part(self, name: &str) -> bool {
        let xml = name.ends_with(".xml");

        match self {
            Self::Word => {
                matches!(
                    name,
                    "word/document.xml"
                        | "word/footnotes.xml"
                        | "word/endnotes.xml"
                        | "word/comments.xml"
                ) || (xml && (name.starts_with("word/header") || name.starts_with("word/footer")))
            }
            Self::Excel => {
                name == "xl/sharedstrings.xml"
                    || (xml
                        && (name.starts_with("xl/worksheets/")
                            || name.starts_with("xl/chartsheets/")
                            || name.starts_with("xl/comments")))
            }
            Self::PowerPoint => {
                (xml && (name.starts_with("ppt/slides/slide")
                    || name.starts_with("ppt/notesslides/notesslide")
                    || name.starts_with("ppt/comments/comment")))
                    || name == "ppt/presentation.xml"
            }
            Self::OpenDocument => name == "content.xml" || name == "meta.xml",
            Self::Pdf => false,
        }
    }
}
