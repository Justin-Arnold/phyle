//! Carrying on in a folder's stage that an earlier run of the job left,
//! when a quit or crash cut it short: what's there already is kept when it
//! matches its source, so a resumed copy doesn't start the folder over.
//!
//! A folder is kept, without the names its source no longer holds. A file
//! is kept when it's the size and age of its source, as the copier sets
//! its age only once its bytes are all written. Anything else is removed
//! and made again: a link, a file cut short, or an item of the wrong kind.

use std::fs;
use std::path::Path;

use crate::backend::local;
use crate::error::{Error, Result};

/// What's at `to` in such a stage, for the source `from` whose metadata is
/// `source`, or `None` for a link: kept when it matches, or removed.
/// Whether it was kept.
pub(super) fn keep(from: &Path, to: &Path, source: Option<&fs::Metadata>) -> Result<bool> {
    let Ok(there) = fs::symlink_metadata(to) else {
        return Ok(false);
    };
    let same = match source {
        Some(source) if source.is_dir() => there.is_dir(),
        Some(source) => {
            there.is_file()
                && there.len() == source.len()
                && there.modified().ok() == source.modified().ok()
        }
        None => false,
    };
    if !same {
        local::remove(to)?;
        return Ok(false);
    }
    if there.is_dir() {
        prune(from, to)?;
    }
    Ok(true)
}

/// Removes what the folder `to` holds that `from` no longer does.
fn prune(from: &Path, to: &Path) -> Result<()> {
    let entries =
        fs::read_dir(to).map_err(|error| Error::io("Unable to read staged folder", to, error))?;
    for entry in entries.flatten() {
        if fs::symlink_metadata(from.join(entry.file_name())).is_err() {
            local::remove(&entry.path())?;
        }
    }
    Ok(())
}
