//! Comparing two local folders: which entries exist on one side only, and
//! which differ in type, size or modification time, and, when asked, in
//! their contents. A folder given as a link to one is followed; links
//! inside are compared as links.

mod walk;

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::location::Location;
use crate::paths;

#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
// The bindings call it `CompareOptions`; JSON never carries a type's own name.
#[serde(rename = "CompareOptions")]
pub struct Options {
    #[serde(default)]
    pub include_hidden: bool,
    /// How many folder levels below the roots to descend.
    #[serde(default = "Options::default_depth")]
    pub max_depth: usize,
    /// Whether files of the same size and time are read to see whether
    /// they really are the same.
    #[serde(default)]
    pub compare_contents: bool,
}

impl Options {
    fn default_depth() -> usize {
        64
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            include_hidden: false,
            max_depth: Self::default_depth(),
            compare_contents: false,
        }
    }
}

/// How an entry differs between the sides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "snake_case")]
// The bindings call it `CompareStatus`; JSON never carries a type's own name.
#[serde(rename = "CompareStatus")]
pub enum Status {
    OnlyLeft,
    OnlyRight,
    LeftNewer,
    RightNewer,
    /// Same age within the tolerance, or no age to go by, but a different
    /// size; or, when contents are compared, different contents.
    Differs,
    /// A folder on one side and not on the other.
    TypeConflict,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OnlyLeft => "only_left",
            Self::OnlyRight => "only_right",
            Self::LeftNewer => "left_newer",
            Self::RightNewer => "right_newer",
            Self::Differs => "differs",
            Self::TypeConflict => "type_conflict",
        }
    }
}

/// One side of a differing entry.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
// The bindings call it `CompareSide`; JSON never carries a type's own name.
#[serde(rename = "CompareSide")]
pub struct Side {
    pub size: Option<u64>,
    pub modified_at: Option<u64>,
    pub is_dir: bool,
}

/// An entry that differs between the sides.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Difference {
    /// `/`-separated, from the roots.
    pub relative_path: String,
    pub name: String,
    pub is_dir: bool,
    pub left: Option<Side>,
    pub right: Option<Side>,
    pub status: Status,
}

/// The differences, sorted by path, and counts of every outcome. Entries
/// that match are only counted.
#[derive(Debug, Clone, Serialize, Default, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    pub left_root: String,
    pub right_root: String,
    pub entries: Vec<Difference>,
    pub only_left: u64,
    pub only_right: u64,
    pub differing: u64,
    pub identical: u64,
    /// Whether the listing stopped at its limit.
    pub truncated: bool,
}

/// Compares two local folders entry by entry, down to `options.max_depth`.
pub async fn folders(left: String, right: String, options: Option<Options>) -> Result<Comparison> {
    let options = options.unwrap_or_default();
    jobs::blocking(move || compare(&left, &right, &options)).await
}

fn compare(left: &str, right: &str, options: &Options) -> Result<Comparison> {
    if [left, right]
        .iter()
        .any(|side| Location::is_remote(side) || Location::is_archive(side))
    {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Folder comparison is available for local folders only.",
        ));
    }

    let left_root = paths::expand(left)?;
    let right_root = paths::expand(right)?;

    ensure_folder(&left_root)?;
    ensure_folder(&right_root)?;

    Ok(walk::Walk::new(&left_root, &right_root, options).run())
}

/// Fails unless `path` is a folder, or a link to one.
fn ensure_folder(path: &Path) -> Result<()> {
    let metadata = std::fs::metadata(path)
        .map_err(|error| Error::io("Unable to read folder for comparison", path, error))?;

    if !metadata.is_dir() {
        return Err(Error::new(
            ErrorKind::NotAFolder,
            "Folder comparison requires a folder on each side.",
        )
        .at(path.to_string_lossy()));
    }

    Ok(())
}

#[cfg(test)]
mod tests;
