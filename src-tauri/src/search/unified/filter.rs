//! The filters a candidate must pass before it is matched: files or folders,
//! categories, extensions, size and modification time.

use std::collections::HashSet;

use crate::search::category::{Category, Kind};
use crate::search::walk::Candidate;

use super::options::SearchOptions;

/// An inclusive range with either end optional.
#[derive(Debug, Clone, Copy)]
struct Bounds {
    min: Option<u64>,
    max: Option<u64>,
}

impl Bounds {
    fn is_reversed(self) -> bool {
        self.min.zip(self.max).is_some_and(|(min, max)| min > max)
    }

    /// Whether `value` is within the bounds. With no bounds anything passes;
    /// with any bound, an unknown value fails.
    fn admits(self, value: Option<u64>) -> bool {
        if self.min.is_none() && self.max.is_none() {
            return true;
        }

        value.is_some_and(|value| {
            !self.min.is_some_and(|min| value < min) && !self.max.is_some_and(|max| value > max)
        })
    }
}

pub(crate) struct Filter {
    files: bool,
    folders: bool,
    /// Empty when any category will do.
    categories: HashSet<Category>,
    /// Lowercase, without the dot. Empty when any extension will do; when not,
    /// folders never pass.
    extensions: HashSet<String>,
    size: Bounds,
    modified: Bounds,
}

impl Filter {
    pub(crate) fn new(options: &SearchOptions) -> Self {
        Self {
            files: options.include_files,
            folders: options.include_directories,
            categories: options.categories.iter().copied().collect(),
            extensions: options
                .extensions
                .iter()
                .map(|extension| {
                    extension
                        .trim()
                        .trim_start_matches('.')
                        .to_ascii_lowercase()
                })
                .filter(|extension| !extension.is_empty())
                .collect(),
            size: Bounds {
                min: options.min_size_bytes,
                max: options.max_size_bytes,
            },
            modified: Bounds {
                min: options.modified_after,
                max: options.modified_before,
            },
        }
    }

    /// Whether a size or time range has its minimum above its maximum.
    pub(crate) fn is_reversed(&self) -> bool {
        self.size.is_reversed() || self.modified.is_reversed()
    }

    pub(crate) fn admits(&self, candidate: &Candidate, category: Category) -> bool {
        let folder = candidate.kind == Kind::Directory;

        if (folder && !self.folders) || (!folder && !self.files) {
            return false;
        }

        if !self.categories.is_empty() && !self.categories.contains(&category) {
            return false;
        }

        if !self.extensions.is_empty()
            && (folder
                || !self
                    .extensions
                    .iter()
                    .any(|extension| has_extension(&candidate.name, extension)))
        {
            return false;
        }

        self.size.admits(candidate.size) && self.modified.admits(candidate.modified)
    }
}

/// Whether `name` ends in `.extension`, case ignored.
fn has_extension(name: &str, extension: &str) -> bool {
    name.to_ascii_lowercase()
        .strip_suffix(extension)
        .is_some_and(|stem| stem.ends_with('.'))
}
