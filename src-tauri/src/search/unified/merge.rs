//! Collecting hits: one per path, the best kept within a bounded buffer so a
//! big walk never holds every match.

use std::collections::HashSet;

use crate::search::rank;

use super::hit::{Hit, MatchedBy};

/// The buffer is sorted and cut once it holds this many times the limit...
const SLACK: usize = 4;
/// ...down to this many times the limit.
const KEEP: usize = 2;

impl Hit {
    /// Folds a later hit for the same path into this one. What `other` adds
    /// (a name match, a content line) is taken and its score added; when it
    /// adds nothing, the better score is kept.
    pub(crate) fn absorb(&mut self, other: Hit) {
        let had_name = self.match_source.has_name();
        let had_content = self.match_source.has_content();
        let adds_name = other.match_source.has_name() && !had_name;
        let adds_content = other.match_source.has_content() && !had_content;

        if adds_name {
            self.match_indices = other.match_indices;
        }

        if adds_content {
            self.line_number = other.line_number;
            self.line_text = other.line_text;
            self.match_start = other.match_start;
            self.match_end = other.match_end;
            self.match_count = other.match_count;
        }

        self.score = if adds_name || adds_content {
            self.score.saturating_add(other.score)
        } else {
            self.score.max(other.score)
        };
        self.match_source = MatchedBy::of(had_name || adds_name, had_content || adds_content)
            .unwrap_or(self.match_source);
    }
}

/// The hits found so far.
pub(crate) struct HitList {
    hits: Vec<Hit>,
    /// Every path ever added, including those since cut from the buffer.
    seen: HashSet<String>,
    limit: usize,
}

impl HitList {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            hits: Vec::new(),
            seen: HashSet::new(),
            limit,
        }
    }

    /// Adds `hit`, or folds it into the listed hit for its path. Returns
    /// whether the path is new. A path seen before whose hit was cut from the
    /// buffer comes back with this hit alone, to compete on its own score.
    pub(crate) fn add(&mut self, hit: Hit) -> bool {
        if !self.seen.insert(hit.path.clone()) {
            match self.hits.iter_mut().find(|listed| listed.path == hit.path) {
                Some(listed) => listed.absorb(hit),
                None => self.push(hit),
            }
            return false;
        }

        self.push(hit);
        true
    }

    /// Lists `hit`, cutting the buffer back once it's full.
    fn push(&mut self, hit: Hit) {
        self.hits.push(hit);

        if self.hits.len() > self.limit.saturating_mul(SLACK).max(self.limit) {
            sort_and_cut(
                &mut self.hits,
                self.limit.saturating_mul(KEEP).max(self.limit),
            );
        }
    }

    /// The best hits, in order, at most the limit.
    pub(crate) fn top(&self) -> Vec<Hit> {
        let mut top = self.hits.clone();
        sort_and_cut(&mut top, self.limit);
        top
    }
}

fn sort_and_cut(hits: &mut Vec<Hit>, len: usize) {
    hits.sort_by(rank::by_rank);
    hits.truncate(len);
}

#[cfg(test)]
mod tests;
