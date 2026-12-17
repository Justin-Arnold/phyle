//! A provider that tells a remote's [`Health`] how its calls went, so what
//! browsing and jobs find shows in the sidebar at once: a call that worked
//! shows the remote connected, and a failure about the connection (a
//! sign-in refused, a server gone, a key not trusted) shows that. Other
//! failures, such as one file that can't be read, change nothing.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use async_trait::async_trait;
use futures::StreamExt;

use super::health::Health;
use crate::error::{Error, Result};
use crate::model::EntryDetails;
use crate::provider::{Caps, Listing, Provider, ReadFile, Stat, Walked, WriteFile};

/// The remote `id`'s provider, recording into `health`.
pub struct Recorded {
    inner: Arc<dyn Provider>,
    id: String,
    health: Arc<Health>,
}

impl Recorded {
    pub fn wrap(inner: Arc<dyn Provider>, id: &str, health: Arc<Health>) -> Arc<dyn Provider> {
        Arc::new(Self {
            inner,
            id: id.to_string(),
            health,
        })
    }

    fn note<T>(&self, result: Result<T>) -> Result<T> {
        self.health.used(&self.id, result.as_ref().map(|_| ()));
        result
    }

    fn note_error(&self, error: &Error) {
        self.health.used(&self.id, Err(error));
    }
}

#[async_trait]
impl Provider for Recorded {
    fn uri(&self, inner: &str) -> String {
        self.inner.uri(inner)
    }

    fn caps(&self) -> Caps {
        self.inner.caps()
    }

    fn home(&self) -> String {
        self.inner.home()
    }

    fn local_path(&self, inner: &str) -> Option<PathBuf> {
        self.inner.local_path(inner)
    }

    fn same_device(&self, from: &str, to: &str) -> bool {
        self.inner.same_device(from, to)
    }

    async fn check(&self) -> Result<()> {
        self.note(self.inner.check().await)
    }

    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        let listing = self.note(self.inner.list(inner).await)?;
        Ok(listing
            .inspect(|batch| {
                if let Err(error) = batch {
                    self.note_error(error);
                }
            })
            .boxed())
    }

    async fn walk(&self, inner: &str) -> Result<Vec<Walked>> {
        self.note(self.inner.walk(inner).await)
    }

    async fn stat(&self, inner: &str) -> Result<Stat> {
        self.note(self.inner.stat(inner).await)
    }

    async fn lookup(&self, inner: &str) -> Result<Option<Stat>> {
        self.note(self.inner.lookup(inner).await)
    }

    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        self.note(self.inner.details(inner).await)
    }

    async fn open_read(&self, inner: &str) -> Result<Box<dyn ReadFile>> {
        self.note(self.inner.open_read(inner).await)
    }

    async fn open_write(&self, inner: &str, if_absent: bool) -> Result<Box<dyn WriteFile>> {
        self.note(self.inner.open_write(inner, if_absent).await)
    }

    async fn create_folder(&self, inner: &str) -> Result<()> {
        self.note(self.inner.create_folder(inner).await)
    }

    async fn create_new_folder(&self, inner: &str) -> Result<()> {
        self.note(self.inner.create_new_folder(inner).await)
    }

    async fn create_file(&self, inner: &str) -> Result<()> {
        self.note(self.inner.create_file(inner).await)
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.note(self.inner.rename(from, to).await)
    }

    async fn rename_if_absent(&self, from: &str, to: &str) -> Result<()> {
        self.note(self.inner.rename_if_absent(from, to).await)
    }

    async fn copy_here(&self, from: &str, to: &str, if_absent: bool) -> Result<()> {
        self.note(self.inner.copy_here(from, to, if_absent).await)
    }

    async fn set_modified(&self, inner: &str, at: SystemTime) -> Result<()> {
        self.note(self.inner.set_modified(inner, at).await)
    }

    async fn delete(&self, inner: &str) -> Result<()> {
        self.note(self.inner.delete(inner).await)
    }

    async fn remove_file(&self, inner: &str) -> Result<()> {
        self.note(self.inner.remove_file(inner).await)
    }

    async fn chmod(&self, inner: &str, mode: u32, recursive: bool) -> Result<()> {
        self.note(self.inner.chmod(inner, mode, recursive).await)
    }

    fn unsupported(&self, what: &str, inner: &str) -> Error {
        self.inner.unsupported(what, inner)
    }
}
