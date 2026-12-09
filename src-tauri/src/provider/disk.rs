//! The local disk, reached directly or as root through sudo.
//!
//! Each operation runs on the blocking pool through [`backend::run`], as the
//! single-item operations always have. Paths are local paths as given, with
//! `~` left for the backend to expand. Files aren't streamed from here yet:
//! copies to and from the disk keep their own code.

use std::path::PathBuf;

use async_trait::async_trait;
use futures::stream::{self, StreamExt};

use super::{Caps, Listing, Provider};
use crate::backend;
use crate::error::Result;
use crate::model::EntryDetails;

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
        let entries = backend::run(self.sudo.clone(), move |fs| fs.list(&path)).await?;
        Ok(stream::once(async { Ok(entries) }).boxed())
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
