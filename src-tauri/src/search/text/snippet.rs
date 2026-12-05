//! A matched line cut down to a snippet around its match, and conversions
//! between byte and character offsets.

/// At most this many characters of a line are shown.
const MAX_CHARS: usize = 260;
/// Characters kept on each side of the match.
const CONTEXT_CHARS: usize = 90;

/// A line, or part of it, with the match as byte offsets into `text`.
pub(crate) struct Snippet {
    pub text: String,
    pub start: usize,
    pub end: usize,
}

impl Snippet {
    /// The line without its line ending. A long line is cut around the match
    /// at bytes `start..end`, with `... ` and ` ...` marking what was cut.
    pub(crate) fn around(line: &str, start: usize, end: usize) -> Self {
        let line = line.trim_end_matches(['\r', '\n']);
        let total = line.chars().count();

        if total <= MAX_CHARS {
            return Self {
                text: line.to_string(),
                start: start.min(line.len()),
                end: end.min(line.len()),
            };
        }

        let match_start = char_offset(line, start.min(line.len()));
        let match_end = char_offset(line, end.min(line.len()));
        let mut first = match_start.saturating_sub(CONTEXT_CHARS);
        let mut last = (match_end + CONTEXT_CHARS).min(total);

        if last.saturating_sub(first) > MAX_CHARS {
            last = (first + MAX_CHARS).min(total);
        }

        if last.saturating_sub(first) < MAX_CHARS && last < total {
            first = last.saturating_sub(MAX_CHARS);
        }

        let first_byte = byte_offset(line, first);
        let last_byte = byte_offset(line, last);
        let mut text = String::new();

        if first > 0 {
            text.push_str("... ");
        }

        let lead = text.len();
        text.push_str(&line[first_byte..last_byte]);

        if last < total {
            text.push_str(" ...");
        }

        let start = lead + start.saturating_sub(first_byte).min(text.len());
        let end = lead + end.saturating_sub(first_byte).min(text.len());

        Self {
            text,
            start,
            end: end.max(start),
        }
    }
}

/// How many characters of `text` come before byte `byte`.
pub(crate) fn char_offset(text: &str, byte: usize) -> usize {
    text.char_indices()
        .take_while(|(index, _)| *index < byte)
        .count()
}

/// The byte where character `chars` of `text` starts, or the end of `text`.
fn byte_offset(text: &str, chars: usize) -> usize {
    text.char_indices()
        .nth(chars)
        .map_or(text.len(), |(index, _)| index)
}
