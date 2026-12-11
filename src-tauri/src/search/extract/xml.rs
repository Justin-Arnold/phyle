//! Collecting the words of XML parts: text, CDATA and character references,
//! with runs of whitespace squeezed to one space, a line break after each
//! paragraph, heading or table row, OpenDocument's tabs and runs of spaces
//! kept, and the whole capped at 8 MiB.

use std::borrow::Cow;

use quick_xml::escape::{resolve_predefined_entity, unescape};
use quick_xml::events::Event;
use quick_xml::Reader;

/// The most text collected from one document.
const TEXT_MAX: usize = 8 * 1024 * 1024;

/// The text collected so far from one document's parts.
#[derive(Default)]
pub(super) struct TextSink {
    text: String,
}

impl TextSink {
    pub(super) fn is_full(&self) -> bool {
        self.text.len() >= TEXT_MAX
    }

    pub(super) fn into_string(self) -> String {
        self.text
    }

    /// Adds the words of one XML part. Malformed XML ends the part early.
    pub(super) fn collect_xml(&mut self, xml: &str) {
        let mut reader = Reader::from_str(xml);

        while !self.is_full() {
            match reader.read_event() {
                Ok(Event::Eof) | Err(_) => break,
                Ok(Event::Text(event)) => {
                    if let Ok(decoded) = event.decode() {
                        let fragment = unescape(&decoded)
                            .map(Cow::into_owned)
                            .unwrap_or_else(|_| decoded.into_owned());
                        self.words(&fragment);
                    }
                }
                Ok(Event::CData(event)) => {
                    if let Ok(decoded) = event.decode() {
                        self.words(&decoded);
                    }
                }
                Ok(Event::GeneralRef(event)) => {
                    if let Ok(Some(character)) = event.resolve_char_ref() {
                        self.words(character.encode_utf8(&mut [0; 4]));
                    } else if let Ok(name) = event.decode() {
                        if let Some(value) = resolve_predefined_entity(&name) {
                            self.words(value);
                        }
                    }
                }
                Ok(Event::End(event)) if ends_line(event.name().as_ref()) => self.line_break(),
                Ok(Event::Empty(event)) => match event.name().as_ref() {
                    name if breaks_line(name) => self.line_break(),
                    b"text:tab" => self.push_capped("\t"),
                    // `text:c` spaces, one when it doesn't say.
                    b"text:s" => {
                        let count = event
                            .try_get_attribute("text:c")
                            .ok()
                            .flatten()
                            .and_then(|count| {
                                std::str::from_utf8(&count.value).ok()?.trim().parse().ok()
                            })
                            .unwrap_or(1_usize)
                            .clamp(1, 64);
                        if !self.text.is_empty() {
                            self.push_capped(&" ".repeat(count));
                        }
                    }
                    _ => {}
                },
                Ok(_) => {}
            }
        }
    }

    /// Adds `fragment` with its whitespace squeezed. A fragment of nothing
    /// but whitespace adds nothing.
    fn words(&mut self, fragment: &str) {
        if fragment.trim().is_empty() || self.is_full() {
            return;
        }

        let mut space_pending = false;

        for character in fragment.chars() {
            if self.is_full() {
                break;
            }

            if character.is_whitespace() {
                space_pending = true;
                continue;
            }

            if space_pending {
                self.space();
                space_pending = false;
            }

            self.push_capped(character.encode_utf8(&mut [0; 4]));
        }

        if space_pending {
            self.space();
        }
    }

    /// One space, unless the text is empty or already ends a word.
    fn space(&mut self) {
        if !self.text.is_empty() && !self.text.ends_with(['\n', ' ']) {
            self.push_capped(" ");
        }
    }

    /// Ends the line: trailing spaces and tabs go, and one line break is
    /// added unless the text is empty or already ends with one.
    fn line_break(&mut self) {
        let kept = self.text.trim_end_matches([' ', '\t']).len();
        self.text.truncate(kept);

        if !self.text.is_empty() && !self.text.ends_with('\n') {
            self.push_capped("\n");
        }
    }

    /// Appends as much of `text` as fits under the cap, cut at a character
    /// boundary.
    fn push_capped(&mut self, text: &str) {
        let mut end = text.len().min(TEXT_MAX.saturating_sub(self.text.len()));

        while !text.is_char_boundary(end) {
            end -= 1;
        }

        self.text.push_str(&text[..end]);
    }
}

/// Elements after which a line ends: paragraphs, OpenDocument headings and
/// table rows.
fn ends_line(name: &[u8]) -> bool {
    name == b"text:h" || matches!(local_name(name), b"p" | b"row" | b"tr")
}

/// Empty elements that stand for a line break.
fn breaks_line(name: &[u8]) -> bool {
    name == b"text:line-break" || matches!(local_name(name), b"br" | b"cr")
}

/// `name` without its namespace prefix.
fn local_name(name: &[u8]) -> &[u8] {
    name.rsplit(|byte| *byte == b':').next().unwrap_or(name)
}
