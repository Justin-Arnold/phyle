//! Archives, read in place. A path here is the whole `archive://` URI of an
//! entry, as the UI gives it, so errors name exactly what was asked for.
//!
//! Listing and details run on the blocking pool. Every change is refused:
//! archives are read-only. Copying out keeps its own code
//! ([`ArchiveRef::extract_to`]).

use async_trait::async_trait;
use futures::stream::{self, StreamExt};

use super::{Listing, Provider};
use crate::archive::{self, ArchiveRef};
use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::model::EntryDetails;

pub struct Archive;

impl Archive {
    fn entry(inner: &str) -> Result<ArchiveRef> {
        ArchiveRef::parse(inner).ok_or_else(|| {
            Error::new(
                ErrorKind::InvalidPath,
                "This isn't an item inside an archive.",
            )
            .at(inner)
        })
    }
}

#[async_trait]
impl Provider for Archive {
    fn uri(&self, inner: &str) -> String {
        inner.to_string()
    }

    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        let entry = Self::entry(inner)?;
        let entries = jobs::blocking(move || entry.list()).await?;
        Ok(stream::once(async { Ok(entries) }).boxed())
    }

    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        let entry = Self::entry(inner)?;
        jobs::blocking(move || entry.details()).await
    }

    async fn create_folder(&self, inner: &str) -> Result<()> {
        Err(archive::read_only(inner))
    }

    async fn create_file(&self, inner: &str) -> Result<()> {
        Err(archive::read_only(inner))
    }

    async fn rename(&self, from: &str, _to: &str) -> Result<()> {
        Err(archive::read_only(from))
    }

    async fn delete(&self, inner: &str) -> Result<()> {
        Err(archive::read_only(inner))
    }

    async fn chmod(&self, inner: &str, _mode: u32, _recursive: bool) -> Result<()> {
        Err(archive::read_only(inner))
    }
}
