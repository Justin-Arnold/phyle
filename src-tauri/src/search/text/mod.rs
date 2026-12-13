//! Content matching: what a line is searched for, and the best matching line
//! of a file with a snippet around its match.

mod file;
mod snippet;

use regex::{Regex, RegexBuilder};

use crate::error::{Error, ErrorKind, Result};

use super::rank;

pub(crate) use file::best_in_file;
pub(crate) use snippet::char_offset;

#[cfg(test)]
pub(crate) use file::{read_capped, READ_BLOCK};

/// What each line of a file is searched for.
#[derive(Debug)]
pub(crate) enum Needle {
    /// The query as typed. `folded` holds it lowercased when case is ignored;
    /// a match is then found in the lowercased line, and its offsets are
    /// taken back to the characters of the line it covers.
    Literal {
        text: String,
        folded: Option<String>,
    },
    Pattern(Regex),
}

impl Needle {
    pub(crate) fn literal(query: &str, case_sensitive: bool) -> Self {
        Self::Literal {
            text: query.to_string(),
            folded: (!case_sensitive).then(|| query.to_lowercase()),
        }
    }

    /// `query` as a regex, or a [`ErrorKind::SearchPattern`] error when it
    /// is not a valid one.
    pub(crate) fn pattern(query: &str, case_sensitive: bool) -> Result<Self> {
        RegexBuilder::new(query)
            .case_insensitive(!case_sensitive)
            .build()
            .map(Self::Pattern)
            .map_err(|error| {
                Error::new(
                    ErrorKind::SearchPattern,
                    format!("Invalid search regex: {error}"),
                )
            })
    }

    /// The byte range of the first match in `line`.
    pub(crate) fn find(&self, line: &str) -> Option<(usize, usize)> {
        match self {
            Self::Pattern(regex) => regex.find(line).map(|found| (found.start(), found.end())),
            Self::Literal {
                folded: Some(folded),
                ..
            } => line
                .to_lowercase()
                .find(folded.as_str())
                .map(|start| unfolded(line, start, start + folded.len())),
            Self::Literal { text, folded: None } => line
                .find(text.as_str())
                .map(|start| (start, start + text.len())),
        }
    }
}

/// The bytes of `line` that bytes `start..end` of its lowercased form came
/// from, widened to whole characters. Lowercasing can change a character's
/// length: İ grows from two bytes to three, the Kelvin sign shrinks from
/// three to one.
fn unfolded(line: &str, start: usize, end: usize) -> (usize, usize) {
    let mut folded = 0;
    let mut from = None;

    for (at, character) in line.char_indices() {
        let next = folded + character.to_lowercase().map(char::len_utf8).sum::<usize>();
        if from.is_none() && start < next {
            from = Some(at);
        }
        if end <= next {
            return (from.unwrap_or(at), at + character.len_utf8());
        }
        folded = next;
    }

    (from.unwrap_or(line.len()), line.len())
}

/// The best matching line of one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LineHit {
    /// 1-based.
    pub number: usize,
    /// The line, or a snippet of it around the match.
    pub text: String,
    /// The match, as byte offsets into `text`.
    pub start: usize,
    pub end: usize,
    /// How many lines matched.
    pub count: usize,
    pub score: i64,
}

/// Collects the lines of one file and keeps the best scoring match. Ties go
/// to the earlier line.
pub(crate) struct BestLine<'a> {
    needle: &'a Needle,
    /// What the file earns for its name and folder.
    bonus: i64,
    best: Option<LineHit>,
    count: usize,
}

impl<'a> BestLine<'a> {
    /// A collector for the file `name` in the folder `folder`.
    pub(crate) fn new(name: &str, folder: &str, needle: &'a Needle) -> Self {
        Self {
            needle,
            bonus: rank::path_bonus(needle, name, folder),
            best: None,
            count: 0,
        }
    }

    pub(crate) fn push(&mut self, number: usize, line: &str) {
        let Some((start, end)) = self.needle.find(line) else {
            return;
        };

        self.count += 1;
        let score = rank::line_score(number, line, start) + self.bonus;

        if self.best.as_ref().is_some_and(|best| score <= best.score) {
            return;
        }

        let snippet = snippet::Snippet::around(line, start, end);
        self.best = Some(LineHit {
            number,
            text: snippet.text,
            start: snippet.start,
            end: snippet.end,
            count: 1,
            score,
        });
    }

    /// Pushes every line of `text`, calling `checkpoint` before each.
    pub(crate) fn scan(
        mut self,
        text: &str,
        mut checkpoint: impl FnMut() -> Result<()>,
    ) -> Result<Option<LineHit>> {
        for (index, line) in text.lines().enumerate() {
            checkpoint()?;
            self.push(index + 1, line);
        }

        Ok(self.finish())
    }

    /// The best line, with the count of matching lines and their bonus.
    pub(crate) fn finish(self) -> Option<LineHit> {
        let count = self.count;

        self.best.map(|mut best| {
            best.count = count;
            best.score = best.score.saturating_add(rank::repeat_bonus(count));
            best
        })
    }
}

#[cfg(test)]
mod tests;
