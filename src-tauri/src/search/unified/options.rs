//! The search request as the UI sends it, with its defaults.

use serde::{Deserialize, Serialize};

use crate::search::category::Category;

/// What a query is matched against.
#[derive(
    Debug, Clone, Copy, Default, Deserialize, Serialize, Eq, Hash, PartialEq, specta::Type,
)]
#[serde(rename_all = "lowercase")]
// The bindings call it `SearchScope`; JSON never carries a type's own name.
#[serde(rename = "SearchScope")]
pub enum Scope {
    Name,
    Content,
    #[default]
    #[serde(rename = "all", alias = "both")]
    All,
}

impl Scope {
    pub(crate) fn reads_names(self) -> bool {
        matches!(self, Self::Name | Self::All)
    }

    pub(crate) fn reads_content(self) -> bool {
        matches!(self, Self::Content | Self::All)
    }
}

/// How to search, as the UI sends it. Every field is optional on the wire.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SearchOptions {
    #[serde(default = "default_limit")]
    pub limit: usize,
    #[serde(default)]
    pub match_scope: Scope,
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(default = "yes")]
    pub respect_ignore: bool,
    #[serde(default = "yes")]
    pub include_files: bool,
    #[serde(default = "yes")]
    pub include_directories: bool,
    #[serde(default)]
    pub follow_symlinks: bool,
    #[serde(default)]
    pub max_depth: Option<usize>,
    #[serde(default)]
    pub categories: Vec<Category>,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default, alias = "minSize")]
    pub min_size_bytes: Option<u64>,
    #[serde(default, alias = "maxSize")]
    pub max_size_bytes: Option<u64>,
    #[serde(default)]
    pub modified_after: Option<u64>,
    #[serde(default)]
    pub modified_before: Option<u64>,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub regex: bool,
    #[serde(
        default = "default_content_bytes",
        alias = "maxContentFileBytes",
        alias = "maxFileBytes"
    )]
    pub max_content_bytes: u64,
}

impl Default for SearchOptions {
    fn default() -> Self {
        Self {
            limit: default_limit(),
            match_scope: Scope::All,
            include_hidden: false,
            respect_ignore: true,
            include_files: true,
            include_directories: true,
            follow_symlinks: false,
            max_depth: None,
            categories: Vec::new(),
            extensions: Vec::new(),
            min_size_bytes: None,
            max_size_bytes: None,
            modified_after: None,
            modified_before: None,
            case_sensitive: false,
            regex: false,
            max_content_bytes: default_content_bytes(),
        }
    }
}

fn yes() -> bool {
    true
}

fn default_limit() -> usize {
    120
}

fn default_content_bytes() -> u64 {
    24 * 1024 * 1024
}
