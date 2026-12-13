//! Fuzzy name matching: a query scored against each candidate's path below
//! the root, with the matched characters reported within its name.

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

use super::walk::Candidate;

/// A name match: its score, and which characters of the name matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NameHit {
    pub score: i64,
    pub indices: Vec<usize>,
}

/// One query, ready to score candidates. Case is smart (an uppercase letter
/// in the query makes it case-sensitive) and accents are folded.
pub(crate) struct NameMatcher {
    pattern: Pattern,
    matcher: Matcher,
    /// An empty query matches everything with a score of zero.
    blank: bool,
    haystack: Vec<char>,
    indices: Vec<u32>,
}

impl NameMatcher {
    pub(crate) fn new(query: &str) -> Self {
        Self {
            pattern: Pattern::new(
                query,
                CaseMatching::Smart,
                Normalization::Smart,
                AtomKind::Fuzzy,
            ),
            matcher: Matcher::new(Config::DEFAULT.match_paths()),
            blank: query.is_empty(),
            haystack: Vec::new(),
            indices: Vec::new(),
        }
    }

    /// How well `candidate`'s relative path matches, if it does at all.
    pub(crate) fn find(&mut self, candidate: &Candidate) -> Option<NameHit> {
        self.indices.clear();

        let score = if self.blank {
            0
        } else {
            self.pattern.indices(
                Utf32Str::new(&candidate.relative, &mut self.haystack),
                &mut self.matcher,
                &mut self.indices,
            )?
        };

        Some(NameHit {
            score: i64::from(score),
            indices: within_name(&candidate.relative, &candidate.name, &self.indices),
        })
    }
}

/// The matched character positions that fall on `name`, the last component of
/// `relative`, counted from the start of the name.
fn within_name(relative: &str, name: &str, indices: &[u32]) -> Vec<usize> {
    let name_len = name.chars().count();
    let name_start = relative.chars().count().saturating_sub(name_len);
    let mut within = indices
        .iter()
        .filter_map(|index| usize::try_from(*index).ok())
        .filter_map(|index| index.checked_sub(name_start))
        .filter(|offset| *offset < name_len)
        .collect::<Vec<_>>();
    within.sort_unstable();
    within.dedup();
    within
}

#[cfg(test)]
mod tests;
