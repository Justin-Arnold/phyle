//! A search request checked and prepared: the query trimmed, the limits
//! clamped, the filters built and the content needle compiled.

use crate::error::{Error, ErrorKind, Result};
use crate::search::text::Needle;
use crate::search::walk::Reach;

use super::filter::Filter;
use super::options::{Scope, SearchOptions};

/// Files bigger than this are never searched by content.
pub(crate) const CONTENT_CAP: u64 = 100 * 1024 * 1024;

/// A request ready to run.
pub(crate) struct Plan {
    /// The query, trimmed.
    pub query: String,
    pub scope: Scope,
    /// How many results are returned, from 1 to 500.
    pub limit: usize,
    pub reach: Reach,
    pub filter: Filter,
    /// What file contents are searched for; `None` when they are not.
    pub needle: Option<Needle>,
    /// The biggest file searched by content.
    pub max_content_bytes: u64,
}

impl Plan {
    /// Checks `options` and prepares a search for `query`. A filter range
    /// whose minimum is above its maximum, or a content regex that does not
    /// compile, is refused before anything is walked.
    pub(crate) fn new(options: SearchOptions, query: &str) -> Result<Self> {
        let query = query.trim();
        let filter = Filter::new(&options);

        if filter.is_reversed() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Search filter ranges must have a minimum that is not greater than the maximum.",
            ));
        }

        let needle = if options.match_scope.reads_content() && !query.is_empty() {
            Some(if options.regex {
                Needle::pattern(query, options.case_sensitive)?
            } else {
                Needle::literal(query, options.case_sensitive)
            })
        } else {
            None
        };

        Ok(Self {
            query: query.to_string(),
            scope: options.match_scope,
            limit: options.limit.clamp(1, 500),
            reach: Reach {
                hidden: options.include_hidden,
                ignore_files: options.respect_ignore,
                follow_links: options.follow_symlinks,
                max_depth: options.max_depth,
            },
            filter,
            needle,
            max_content_bytes: content_cap(options.max_content_bytes),
        })
    }

    pub(crate) fn reads_names(&self) -> bool {
        self.scope.reads_names()
    }

    pub(crate) fn reads_content(&self) -> bool {
        self.needle.is_some()
    }

    /// Whether there is nothing to match: content only, with a blank query.
    pub(crate) fn is_idle(&self) -> bool {
        !self.reads_names() && !self.reads_content()
    }

    /// Whether only names are matched, so the walk's candidates can be kept
    /// in, and taken from, the name index.
    pub(crate) fn names_only(&self) -> bool {
        self.reads_names() && !self.reads_content()
    }
}

/// The requested content size limit, kept between 1 KiB and [`CONTENT_CAP`].
pub(crate) fn content_cap(requested: u64) -> u64 {
    requested.clamp(1024, CONTENT_CAP)
}
