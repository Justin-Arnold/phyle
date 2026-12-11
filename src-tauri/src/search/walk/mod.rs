//! Walking a search root: what each entry met becomes ([`Candidate`]), how
//! far a walk reaches ([`Reach`]), and the local and remote walkers that feed
//! a [`Sweep`](crate::search::unified::Sweep).

mod local;
mod remote;

use super::category::Kind;

pub(crate) use local::{local_root, search_local};
#[cfg(test)]
pub(crate) use remote::search_at;
pub(crate) use remote::search_remote;

/// One entry met on a walk, as matching and the filters see it.
#[derive(Debug, Clone)]
pub(crate) struct Candidate {
    pub name: String,
    pub path: String,
    /// The folder holding the entry.
    pub parent: String,
    pub kind: Kind,
    /// The entry's path below the root, `/`-separated: what names are
    /// fuzzy matched against.
    pub relative: String,
    pub size: Option<u64>,
    /// Seconds since the Unix epoch.
    pub modified: Option<u64>,
}

/// How far a walk reaches.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reach {
    /// Whether hidden entries are walked.
    pub hidden: bool,
    /// Whether `.gitignore` and `.ignore` files are honoured (local only).
    pub ignore_files: bool,
    /// Whether symlinks are followed.
    pub follow_links: bool,
    /// How many levels below the root are walked; at least one.
    pub max_depth: Option<usize>,
}

#[cfg(test)]
mod tests;
