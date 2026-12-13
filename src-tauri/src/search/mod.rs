//! Search under a local or remote folder by name, by content, or both, with
//! category, extension, size and date filters. Recent name scans are kept in
//! a [`NameIndex`] so a narrowing query does not walk the tree again.

mod category;
mod events;
mod extract;
mod index;
mod names;
mod rank;
mod text;
mod unified;
mod walk;

#[cfg(test)]
pub(crate) mod fixtures;

pub use category::{Category, Kind};
pub use events::SearchBatch;
pub use index::NameIndex;
pub use unified::{run, Hit, MatchedBy, Scope, SearchOptions, SearchResults};

pub(crate) use category::media_mime;
pub(crate) use walk::local_root;

/// Whether `bytes` look like binary data: a NUL in the first 8 KiB.
pub fn looks_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8192).any(|byte| *byte == 0)
}
