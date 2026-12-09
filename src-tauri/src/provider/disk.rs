//! The local disk, reached directly or as root through sudo.
//!
//! Each operation runs on the blocking pool through [`backend::run`], as the
//! single-item operations always have. A listing without sudo is read on a
//! blocking thread of its own and handed over as it's read. Paths are local
//! paths as given, with `~` left for the backend to expand. Files aren't
//! streamed from here yet: copies to and from the disk keep their own code.

use std::path::PathBuf;

use async_trait::async_trait;
use futures::stream::{self, StreamExt};
use tokio::sync::mpsc;

use super::{Caps, Listing, Provider};
use crate::backend;
use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails};

/// How many entries a local listing hands over at a time.
const LIST_BATCH: usize = 256;

/// What the thread reading a folder sends: a batch, an error, or `None` once
/// it has read everything.
type Read = Result<Option<Vec<Entry>>>;

pub struct Disk {
    /// The sudo password, when the operations run as root.
    sudo: Option<String>,
}

impl Disk {
    pub fn new(sudo: Option<String>) -> Self {
        Self { sudo }
    }
}

#[async_trait]
impl Provider for Disk {
    fn uri(&self, inner: &str) -> String {
        inner.to_string()
    }

    fn caps(&self) -> Caps {
        Caps {
            rename: true,
            ..Caps::default()
        }
    }

    fn local_path(&self, inner: &str) -> Option<PathBuf> {
        Some(PathBuf::from(inner))
    }

    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        let path = inner.to_string();
        if self.sudo.is_some() {
            // sudo's `find` answers all at once.
            let entries = backend::run(self.sudo.clone(), move |fs| fs.list(&path)).await?;
            return Ok(stream::once(async { Ok(entries) }).boxed());
        }

        Ok(read_folder(path))
    }

    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        let path = inner.to_string();
        backend::run(self.sudo.clone(), move |fs| fs.details(&path)).await
    }

    async fn create_folder(&self, inner: &str) -> Result<()> {
        let path = inner.to_string();
        backend::run(self.sudo.clone(), move |fs| fs.create_folder(&path)).await
    }

    async fn create_file(&self, inner: &str) -> Result<()> {
        let path = inner.to_string();
        backend::run(self.sudo.clone(), move |fs| fs.create_file(&path)).await
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (from, to) = (from.to_string(), to.to_string());
        backend::run(self.sudo.clone(), move |fs| fs.rename(&from, &to)).await
    }

    async fn delete(&self, inner: &str) -> Result<()> {
        let path = inner.to_string();
        backend::run(self.sudo.clone(), move |fs| fs.delete(&path)).await
    }

    async fn chmod(&self, inner: &str, mode: u32, recursive: bool) -> Result<()> {
        let path = inner.to_string();
        backend::run(self.sudo.clone(), move |fs| {
            fs.chmod(&path, mode, recursive)
        })
        .await
    }
}

/// Reads the local folder `path` on a blocking thread, LIST_BATCH entries at a
/// time, two batches ahead of the reader at most. Dropping the stream stops
/// the thread at its next batch.
fn read_folder(path: String) -> Listing<'static> {
    let (sender, receiver) = mpsc::channel::<Read>(2);
    tauri::async_runtime::spawn_blocking(move || {
        let read = backend::local::list_each(&path, LIST_BATCH, |batch| {
            sender.blocking_send(Ok(Some(batch))).is_ok()
        });
        let _ = sender.blocking_send(read.map(|()| None));
    });

    stream::unfold(Some(receiver), |receiver| async move {
        let mut receiver = receiver?;
        match receiver.recv().await {
            Some(Ok(Some(batch))) => Some((Ok(batch), Some(receiver))),
            Some(Ok(None)) => None,
            Some(Err(error)) => Some((Err(error), None)),
            // The thread ended without saying it was done: it panicked.
            None => Some((
                Err(Error::new(
                    ErrorKind::TaskJoin,
                    "Listing the folder failed.",
                )),
                None,
            )),
        }
    })
    .boxed()
}
