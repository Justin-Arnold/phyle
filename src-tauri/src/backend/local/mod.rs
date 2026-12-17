//! [`LocalFs`]: the local filesystem, reached directly as the current user.

mod ops;
mod owner;
mod perms;
mod read;
#[cfg(test)]
mod tests;

pub(crate) use ops::remove;
pub(crate) use ops::remove_each;
pub(crate) use perms::{perms_from_mode, perms_of, Mode};

use super::Backend;
use crate::error::Result;
use crate::model::{Entry, EntryDetails};
use crate::paths;

/// The entries of the local folder `path`, unsorted, handed to `send` `batch`
/// at a time as they're read. It stops early once `send` returns false.
pub(crate) fn list_each(
    path: &str,
    batch: usize,
    send: impl FnMut(Vec<Entry>) -> bool,
) -> Result<()> {
    read::each(&paths::expand(path)?, batch, send)
}

/// Local items as the current user. Absolute filenames stay exact and `~` is expanded first.
#[derive(Debug, Default, Clone, Copy)]
pub struct LocalFs;

impl Backend for LocalFs {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        read::list(&paths::expand(path)?)
    }

    fn details(&self, path: &str) -> Result<EntryDetails> {
        read::details(&paths::expand(path)?)
    }

    fn create_folder(&self, path: &str) -> Result<()> {
        ops::create_folder(&paths::expand(path)?)
    }

    fn create_file(&self, path: &str) -> Result<()> {
        ops::create_file(&paths::expand(path)?)
    }

    fn chmod(&self, path: &str, mode: u32, recursive: bool) -> Result<()> {
        ops::chmod(&paths::expand(path)?, mode & 0o7777, recursive)
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        ops::rename(&paths::expand(from)?, &paths::expand(to)?)
    }

    fn delete(&self, path: &str) -> Result<()> {
        remove(&paths::expand(path)?)
    }
}
