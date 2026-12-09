//! A search result as the UI reads it, built from a candidate's name match,
//! its best content line, or both.

use serde::Serialize;

use crate::search::category::{Category, Kind};
use crate::search::names::NameHit;
use crate::search::text::{char_offset, LineHit};
use crate::search::walk::Candidate;

/// What a hit was matched by. The variants are declared from weakest to
/// strongest, which is how hits are ordered first.
#[derive(Debug, Clone, Copy, Serialize, Eq, PartialEq, Ord, PartialOrd, specta::Type)]
pub enum MatchedBy {
    #[serde(rename = "content")]
    Content,
    #[serde(rename = "name")]
    Name,
    #[serde(rename = "both")]
    Both,
}

impl MatchedBy {
    /// The source for a match by name, by content, or both; `None` for
    /// neither.
    pub(crate) fn of(name: bool, content: bool) -> Option<Self> {
        match (name, content) {
            (true, true) => Some(Self::Both),
            (true, false) => Some(Self::Name),
            (false, true) => Some(Self::Content),
            (false, false) => None,
        }
    }

    pub(crate) fn has_name(self) -> bool {
        matches!(self, Self::Name | Self::Both)
    }

    pub(crate) fn has_content(self) -> bool {
        matches!(self, Self::Content | Self::Both)
    }
}

/// One result. The line fields are present only for a content match, with
/// the match given in characters of `line_text`.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub name: String,
    pub path: String,
    pub parent_path: String,
    pub kind: Kind,
    pub category: Category,
    pub size: Option<u64>,
    pub modified_at: Option<u64>,
    pub match_source: MatchedBy,
    /// Characters of `name` the query matched.
    pub match_indices: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_number: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_start: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_end: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub match_count: Option<usize>,
    pub score: i64,
}

/// What a search returns once it is done.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchResults {
    pub results: Vec<Hit>,
    pub scanned_entries: u64,
    pub matched_entries: u64,
}

impl Hit {
    /// The hit for `candidate`, scored as its name and content scores
    /// together, or `None` when it matched neither way.
    pub(crate) fn new(
        candidate: &Candidate,
        category: Category,
        name: Option<NameHit>,
        line: Option<LineHit>,
    ) -> Option<Self> {
        let match_source = MatchedBy::of(name.is_some(), line.is_some())?;
        let name_score = name.as_ref().map_or(0, |name| name.score);
        let line_score = line.as_ref().map_or(0, |line| line.score);
        let mut hit = Self {
            name: candidate.name.clone(),
            path: candidate.path.clone(),
            parent_path: candidate.parent.clone(),
            kind: candidate.kind,
            category,
            size: candidate.size,
            modified_at: candidate.modified,
            match_source,
            match_indices: name.map(|name| name.indices).unwrap_or_default(),
            line_number: None,
            line_text: None,
            match_start: None,
            match_end: None,
            match_count: None,
            score: name_score.saturating_add(line_score),
        };

        if let Some(line) = line {
            hit.show_line(line);
        }

        Some(hit)
    }

    /// Sets the line fields from `line`, its byte offsets turned into
    /// character offsets.
    fn show_line(&mut self, line: LineHit) {
        let start = char_offset(&line.text, line.start.min(line.text.len()));
        let end = char_offset(&line.text, line.end.min(line.text.len()));

        self.line_number = Some(line.number);
        self.match_start = Some(start);
        self.match_end = Some(end.max(start));
        self.match_count = Some(line.count);
        self.line_text = Some(line.text);
    }
}
