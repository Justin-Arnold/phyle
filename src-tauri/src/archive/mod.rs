//! Archives: browsing zip, tar, tar.gz, tar.zst and 7z files and copying
//! entries out of them, and creating and unpacking whole archives.

mod browse;
mod copy_out;
mod create;
mod entry;
mod error;
mod format;
mod measure;
mod progress;
mod read;
mod stage;
pub mod task;
mod unpack;
mod uri;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails};

pub use create::{pack, pack_staged, PackOptions};
pub use format::{PackFormat, PackLevel};
pub use unpack::unpack;

/// An entry inside an archive file: `archive://<file>!/<inner path>`. An
/// empty inner path is the archive's root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRef {
    file: PathBuf,
    inner: String,
}

impl ArchiveRef {
    /// Reads an `archive://` URI. A malformed one, with a bad percent escape,
    /// a `..` component or no archive file, is not an archive entry.
    pub fn parse(uri: &str) -> Option<Self> {
        uri::parse(uri)
    }

    /// The archive file.
    pub fn file(&self) -> &Path {
        &self.file
    }

    /// The entry's path inside the archive, `/`-separated.
    pub fn inner(&self) -> &str {
        &self.inner
    }

    /// The entry's children, when it is a folder.
    pub fn list(&self) -> Result<Vec<Entry>> {
        browse::list(self, &AtomicBool::new(false))
    }

    /// [`ArchiveRef::list`], given up with `Cancelled` once `stop` is set.
    pub fn list_until(&self, stop: &AtomicBool) -> Result<Vec<Entry>> {
        browse::list(self, stop)
    }

    pub fn details(&self) -> Result<EntryDetails> {
        browse::details(self)
    }

    /// Extracts the entry, a file, to a temporary file and returns its path.
    pub fn materialize(&self) -> Result<PathBuf> {
        copy_out::materialize(self)
    }

    /// Extracts the entry, file or folder, to `destination`.
    pub fn extract_to(&self, destination: &Path, overwrite: bool) -> Result<()> {
        copy_out::extract(self, destination, overwrite, None, |_| Ok(()), |_| Ok(()))
    }

    /// [`ArchiveRef::extract_to`], running `before` ahead of each entry it
    /// writes, with where the entry goes, and `wrote` with the bytes of
    /// each read as a file is written; an error from either stops there.
    pub fn extract_each<B, W>(
        &self,
        destination: &Path,
        overwrite: bool,
        stage: Option<&str>,
        before: B,
        wrote: W,
    ) -> Result<()>
    where
        B: FnMut(&Path) -> Result<()>,
        W: FnMut(u64) -> Result<()>,
    {
        copy_out::extract(self, destination, overwrite, stage, before, wrote)
    }

    /// Up to `limit` bytes of the file the entry is, and whether it goes on
    /// past them. Only that entry is decoded: a zip goes straight to it, and
    /// a tar or 7z is read up to it and no further.
    pub fn read_head(&self, limit: u64) -> Result<(Vec<u8>, bool)> {
        copy_out::read_head(self, limit)
    }

    /// What copying the entry out moves: the bytes of its files, and its
    /// entries with itself and each folder its paths imply, as an upload of
    /// the copy counts them.
    pub fn measure(&self) -> Result<(u64, u64)> {
        browse::measure(self)
    }

    /// The entry's own `archive://` URI.
    pub fn uri(&self) -> String {
        uri::compose(&self.file, &self.inner)
    }
}

/// The error for a change inside an archive, which can only be read.
pub fn read_only(path: &str) -> Error {
    Error::new(
        ErrorKind::ReadOnly,
        "Archive browsing is read-only. Copy items out of the archive instead.",
    )
    .at(path)
}
