//! Providers: every place files live, reached through one async trait.
//!
//! A [`Provider`] carries out single operations on one place: the local disk,
//! an archive, or a remote. Each takes the place's own paths (an absolute
//! local path, a path inside an archive, an object path on a remote) and
//! reports failures with Phyle's error kinds, so the code above them never
//! sees a protocol's own types. What spans more than one operation, such as
//! a staged replace or a folder copy, is written once above the trait.
//!
//! Remote providers report failures by what they were doing: a failed stat is
//! [`ErrorKind::RemoteStatFailed`], a failed delete
//! [`ErrorKind::RemoteDeleteFailed`], something already at a destination
//! [`ErrorKind::Exists`], an operation the service lacks
//! [`ErrorKind::Unsupported`], and anything else [`ErrorKind::RemoteFailed`].
//! Each error names the path the provider worked on; callers that report a
//! different item rename it with [`Error::at`].

pub mod archive;
pub mod at;
pub mod dal;
pub mod disk;
pub mod listing;
pub mod object;
pub mod prompt;
pub mod read_ahead;
pub mod recent;
pub mod registry;
pub mod sftp;
pub mod smb;
pub mod stage;
pub mod transfer;

#[cfg(test)]
mod tests;

pub use at::{open, open_remote, At, Head, Measured, Role};

use std::ops::Range;
use std::path::PathBuf;
use std::time::SystemTime;

use async_trait::async_trait;
use bytes::Bytes;
use futures::stream::BoxStream;

use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails, EntryKind};

/// A folder's entries as they arrive, in batches and in no particular order.
pub type Listing<'a> = BoxStream<'a, Result<Vec<Entry>>>;

/// What one provider can do beyond the operations every provider has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caps {
    /// Renames on the service itself, so a staged file can replace another.
    pub rename: bool,
    /// Copies a file on the service itself.
    pub copy: bool,
    /// Copies a file only if nothing is at the destination, in one step.
    pub copy_if_absent: bool,
    /// Writes a file only if nothing is at the destination, in one step.
    pub write_if_absent: bool,
    /// Renames a file or folder only if nothing is at the destination, in
    /// one step, so a stage can be put in place without replacing anything.
    pub rename_if_absent: bool,
}

/// What a stat says about one item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stat {
    pub kind: EntryKind,
    /// The length of a file; 0 for anything else.
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub modified_at: Option<u64>,
}

impl Stat {
    pub fn is_dir(&self) -> bool {
        self.kind == EntryKind::Directory
    }

    pub fn is_file(&self) -> bool {
        self.kind == EntryKind::File
    }
}

/// One item under a folder that [`Provider::walk`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Walked {
    /// The item's own path on the provider.
    pub inner: String,
    pub kind: EntryKind,
}

/// An open file to read ranges of.
#[async_trait]
pub trait ReadFile: Send + Sync {
    /// The bytes in `range`; fewer only if the file is shorter.
    async fn read(&self, range: Range<u64>) -> Result<Bytes>;
}

/// A file being written. Nothing is final until [`WriteFile::close`] returns,
/// and a writer that fails must be given [`WriteFile::abort`].
#[async_trait]
pub trait WriteFile: Send {
    async fn write(&mut self, bytes: Bytes) -> Result<()>;
    /// Finishes the file and returns the length the service stored.
    async fn close(&mut self) -> Result<u64>;
    /// Throws the write away, as far as the service can.
    async fn abort(&mut self);
}

/// One place files live. See the module documentation for how paths and
/// errors work.
#[async_trait]
pub trait Provider: Send + Sync {
    /// The path the UI uses for `inner`.
    fn uri(&self, inner: &str) -> String;

    fn caps(&self) -> Caps {
        Caps::default()
    }

    /// Where the remote opens, as a URI: its root, unless the service says
    /// otherwise.
    fn home(&self) -> String {
        self.uri("")
    }

    /// Where `inner` is on the local filesystem, when the provider reaches it
    /// through one: the disk itself, or a remote's mount. Never does I/O.
    fn local_path(&self, _inner: &str) -> Option<PathBuf> {
        None
    }

    /// Whether `from` and `to` are on one device, so a drag between them
    /// moves rather than copies. A remote is one device unless it says not.
    /// Never does I/O.
    fn same_device(&self, _from: &str, _to: &str) -> bool {
        true
    }

    /// Checks that the provider can be reached.
    async fn check(&self) -> Result<()> {
        Ok(())
    }

    /// The entries of the folder `inner`.
    async fn list(&self, inner: &str) -> Result<Listing<'_>>;

    /// Everything under the folder `inner`, at any depth, without the folder
    /// itself.
    async fn walk(&self, inner: &str) -> Result<Vec<Walked>> {
        Err(self.unsupported("Walking a folder", inner))
    }

    async fn stat(&self, inner: &str) -> Result<Stat> {
        Err(self.unsupported("Reading an item's metadata", inner))
    }

    /// Where `inner` really is, every link on the way followed, as the
    /// remote names it; `None` when the remote can't say.
    async fn real_path(&self, _inner: &str) -> Result<Option<String>> {
        Ok(None)
    }

    /// Like [`Provider::stat`], with `None` for an item that isn't there.
    async fn lookup(&self, inner: &str) -> Result<Option<Stat>> {
        Err(self.unsupported("Reading an item's metadata", inner))
    }

    async fn details(&self, inner: &str) -> Result<EntryDetails>;

    async fn open_read(&self, inner: &str) -> Result<Box<dyn ReadFile>> {
        Err(self.unsupported("Reading a file", inner))
    }

    /// Opens `inner` for writing. With `if_absent`, a service that can refuses
    /// the write when something is already there; one that can't writes
    /// anyway, so callers check first.
    async fn open_write(&self, inner: &str, _if_absent: bool) -> Result<Box<dyn WriteFile>> {
        Err(self.unsupported("Writing a file", inner))
    }

    async fn create_folder(&self, inner: &str) -> Result<()>;

    /// Manual New Folder must report a collision. Copies can reuse a
    /// directory on services where create_folder is idempotent.
    async fn create_new_folder(&self, inner: &str) -> Result<()> {
        self.create_folder(inner).await
    }

    async fn create_file(&self, inner: &str) -> Result<()>;

    async fn rename(&self, from: &str, to: &str) -> Result<()>;

    /// Renames `from` to `to`, file or folder, refusing with
    /// [`ErrorKind::Exists`] when something is at `to`, even something that
    /// appeared a moment ago. See [`Caps::rename_if_absent`].
    async fn rename_if_absent(&self, from: &str, _to: &str) -> Result<()> {
        Err(self.unsupported("Renaming without replacing", from))
    }

    /// Copies the file `from` to `to` on the service itself, refusing with
    /// [`ErrorKind::Unsupported`] when the service can't.
    async fn copy_here(&self, from: &str, _to: &str, _if_absent: bool) -> Result<()> {
        Err(self.unsupported("Copying on the server", from))
    }

    /// Gives the closed file `inner` the modified time `at`, refusing with
    /// [`ErrorKind::Unsupported`] when the service can't. A copy calls it
    /// once its file is written, so the copy keeps its source's time.
    async fn set_modified(&self, inner: &str, _at: SystemTime) -> Result<()> {
        Err(self.unsupported("Setting a modified time", inner))
    }

    /// Deletes the item `inner`, and a folder's contents with it.
    async fn delete(&self, inner: &str) -> Result<()>;

    /// Deletes the file `inner` without looking at it first.
    async fn remove_file(&self, inner: &str) -> Result<()> {
        self.delete(inner).await
    }

    async fn chmod(&self, inner: &str, _mode: u32, _recursive: bool) -> Result<()> {
        Err(self.unsupported("Editing permissions", inner))
    }

    /// The refusal for an operation this provider doesn't have.
    fn unsupported(&self, what: &str, inner: &str) -> Error {
        Error::new(
            ErrorKind::Unsupported,
            format!("{what} isn't supported here."),
        )
        .at(self.uri(inner))
    }
}

/// The refusal for a copy or write onto something already there.
pub(crate) fn occupied(uri: String) -> Error {
    Error::new(
        ErrorKind::Exists,
        "An item already exists at the destination.",
    )
    .at(uri)
}
