//! Opening a path: which provider holds it, and the operations on it that
//! callers share, such as a remote's short-lived listings and the bounded
//! reads previews and search make.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures::future;
use futures::stream::{self, StreamExt};

use super::archive::Archive;
use super::disk::Disk;
use super::{listing, object, transfer, Provider};
use crate::backend::sort_listing;
use crate::error::{Error, ErrorKind, Result};
use crate::jobs::{JobCtx, TransferControl};
use crate::location::Location;
use crate::model::{Entry, EntryDetails, EntryKind};
use crate::opened;
use crate::remote::{RemoteRef, Remotes};

/// What a remote connection is wanted for. Browsing stays quick while a
/// transfer runs once a remote can give each its own session; for now both
/// share one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// Listing, details, previews and opening.
    Browse,
    /// Copies, moves, deletes, sizes, search, staging and edit sync.
    Transfer,
}

/// An item and the provider that holds it.
#[derive(Clone)]
pub struct At<'a> {
    provider: Arc<dyn Provider>,
    inner: String,
    remote: Option<RemoteRef>,
    remotes: &'a Remotes,
}

/// The start of a file, or the whole of a small one.
impl<'a> At<'a> {
    /// The remote item `remote` on `provider`, for tests that make their
    /// own provider.
    #[cfg(test)]
    pub(crate) fn on(provider: Arc<dyn Provider>, remote: RemoteRef, remotes: &'a Remotes) -> Self {
        Self {
            provider,
            inner: remote.inner.clone(),
            remote: Some(remote),
            remotes,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Head {
    pub bytes: Vec<u8>,
    /// Whether the file goes on past `bytes`.
    pub truncated: bool,
    pub total_bytes: u64,
}

/// What [`At::measure`] counts below one or more items.
#[derive(Debug, Clone, Default)]
pub struct Measured {
    pub logical_bytes: u64,
    pub disk_bytes: u64,
    pub files: u64,
    pub directories: u64,
    pub symlinks: u64,
    pub skipped: u64,
    pub processed_entries: u64,
}

/// How many items a remote measure goes through between reports.
pub const MEASURE_REPORT_EVERY: u64 = 64;

/// `work`, given up with [`ErrorKind::TimedOut`] after [`listing::STALL`]
/// without an answer.
async fn within_stall<T>(
    uri: &str,
    work: impl std::future::Future<Output = Result<T>>,
) -> Result<T> {
    tokio::time::timeout(listing::STALL, work)
        .await
        .unwrap_or_else(|_| {
            Err(Error::new(
                ErrorKind::TimedOut,
                format!(
                    "The server didn't answer for {} seconds.",
                    listing::STALL.as_secs()
                ),
            )
            .at(uri))
        })
}

/// Whether a failure ends a measure rather than skipping one item: a
/// cancel, or a server that stopped answering or can't be reached, where
/// every item after would fail the same way.
fn ends_measuring(error: &Error) -> bool {
    matches!(
        error.kind,
        ErrorKind::Cancelled | ErrorKind::TimedOut | ErrorKind::RemoteUnreachable
    )
}

/// Opens `path`: a local path on the disk (as root when `sudo` is given), an
/// entry inside an archive, or an item on a remote, reached through its live
/// connection.
pub async fn open<'a>(
    remotes: &'a Remotes,
    path: &str,
    sudo: Option<String>,
    role: Role,
) -> Result<At<'a>> {
    match Location::parse(path) {
        Location::Local(_) => Ok(At {
            provider: Arc::new(Disk::new(sudo)),
            inner: path.to_string(),
            remote: None,
            remotes,
        }),
        Location::Archive(_) => Ok(At {
            provider: Arc::new(Archive),
            inner: path.to_string(),
            remote: None,
            remotes,
        }),
        Location::Remote(remote) => open_remote(remotes, remote, role).await,
    }
}

/// Opens the remote item `remote`.
pub async fn open_remote(remotes: &Remotes, remote: RemoteRef, role: Role) -> Result<At<'_>> {
    Ok(At {
        provider: remotes.provider(&remote.remote, role).await?,
        inner: remote.inner.clone(),
        remote: Some(remote),
        remotes,
    })
}

impl<'a> At<'a> {
    pub fn provider(&self) -> &dyn Provider {
        self.provider.as_ref()
    }

    /// The item's path in its provider's own terms.
    pub fn inner(&self) -> &str {
        &self.inner
    }

    /// The item, when it's on a remote.
    pub fn remote(&self) -> Option<&RemoteRef> {
        self.remote.as_ref()
    }

    pub fn uri(&self) -> String {
        self.provider.uri(&self.inner)
    }

    /// Another item of the same provider, at its path `inner`.
    pub fn at(&self, inner: String) -> At<'a> {
        At {
            provider: self.provider.clone(),
            remote: self.remote.as_ref().map(|remote| RemoteRef {
                remote: remote.remote.clone(),
                inner: inner.clone(),
            }),
            inner,
            remotes: self.remotes,
        }
    }

    /// The folder's entries, sorted as the UI shows them. A remote's are
    /// kept for a moment.
    pub async fn list(&self) -> Result<Vec<Entry>> {
        let mut entries = Vec::new();
        self.list_to(|batch| {
            entries.extend(batch);
            Ok(())
        })
        .await?;
        sort_listing(&mut entries);
        Ok(entries)
    }

    /// The folder's entries in no particular order, handed to `send` in
    /// batches as they arrive, at the pace [`listing::pace`] sets. A remote's
    /// listing is kept for a moment once it's complete, and one still kept
    /// comes at once.
    pub async fn list_to(&self, mut send: impl FnMut(Vec<Entry>) -> Result<()>) -> Result<()> {
        let uri = self.uri();
        let Some(remote) = &self.remote else {
            return listing::pace(self.provider.list(&self.inner), &uri, send).await;
        };

        let recent = self.remotes.recent();
        if let Some(entries) = recent.listing(remote) {
            // Kept entries go out in batches too, so a big folder isn't one message.
            let kept = stream::once(future::ready(Ok(entries))).boxed();
            return listing::pace(future::ready(Ok(kept)), &uri, send).await;
        }

        let changes = recent.changes(&remote.remote);
        let mut entries = Vec::new();
        listing::pace(self.provider.list(&self.inner), &uri, |batch| {
            entries.extend(batch.iter().cloned());
            send(batch)
        })
        .await?;
        sort_listing(&mut entries);
        recent.keep_listing(remote, entries, changes);
        Ok(())
    }

    /// The item's details; a remote's are kept for a moment.
    pub async fn details(&self) -> Result<EntryDetails> {
        let Some(remote) = &self.remote else {
            return self.provider.details(&self.inner).await;
        };

        let recent = self.remotes.recent();
        if let Some(details) = recent.details(remote) {
            return Ok(details);
        }

        let changes = recent.changes(&remote.remote);
        let details = self.provider.details(&self.inner).await?;
        recent.keep_details(remote, details.clone(), changes);
        Ok(details)
    }

    pub async fn create_folder(&self) -> Result<()> {
        self.provider.create_new_folder(&self.inner).await?;
        self.forget();
        Ok(())
    }

    pub async fn create_file(&self) -> Result<()> {
        self.provider.create_file(&self.inner).await?;
        self.forget();
        Ok(())
    }

    pub async fn delete(&self) -> Result<()> {
        self.provider.delete(&self.inner).await?;
        self.forget();
        Ok(())
    }

    /// Forgets what a remote said about the item, its folder and everything
    /// in it.
    pub fn forget(&self) {
        if let Some(remote) = &self.remote {
            self.remotes.recent().forget(remote);
        }
    }

    /// Up to `max_bytes` from the start of the file, as one read. A read
    /// that ends early isn't refused: a preview shows what came.
    pub async fn read_head(&self, max_bytes: u64) -> Result<Head> {
        let total_bytes = self.file_size().await?;
        let read_bytes = total_bytes.min(max_bytes);
        let bytes = if read_bytes == 0 {
            Vec::new()
        } else {
            self.provider
                .open_read(&self.inner)
                .await?
                .read(0..read_bytes)
                .await?
                .to_vec()
        };

        Ok(Head {
            bytes,
            truncated: total_bytes > read_bytes,
            total_bytes,
        })
    }

    /// The whole file when it's at most `max_bytes`, read in chunks with
    /// `checkpoint` asked before and after each one; nothing but its size
    /// when it's bigger. A read that ends early is refused.
    pub async fn read_whole(
        &self,
        max_bytes: u64,
        mut checkpoint: impl FnMut() -> Result<()>,
    ) -> Result<Head> {
        checkpoint()?;
        let total_bytes = self.file_size().await?;
        checkpoint()?;

        if total_bytes > max_bytes {
            return Ok(Head {
                bytes: Vec::new(),
                truncated: true,
                total_bytes,
            });
        }

        let mut bytes = Vec::new();

        if total_bytes > 0 {
            let reader = self.provider.open_read(&self.inner).await?;
            let mut offset = 0;

            loop {
                checkpoint()?;
                if offset >= total_bytes {
                    break;
                }

                let end = offset.saturating_add(transfer::CHUNK).min(total_bytes);
                bytes.extend_from_slice(&reader.read(offset..end).await?);
                offset = end;
                checkpoint()?;
            }

            if let Some(remote) = &self.remote {
                transfer::check_length(
                    &remote.remote,
                    &remote.inner,
                    total_bytes,
                    bytes.len() as u64,
                )?;
            }
        }

        Ok(Head {
            bytes,
            truncated: false,
            total_bytes,
        })
    }

    /// Reads the whole file in chunks, handing each to `each`, and returns
    /// how many bytes there were. A read that ends early is refused, and
    /// anything but a file is refused with `not_a_file`.
    pub async fn read_each(
        &self,
        not_a_file: &str,
        mut each: impl FnMut(&[u8]) -> Result<()>,
    ) -> Result<u64> {
        let stat = self.provider.stat(&self.inner).await?;
        if !stat.is_file() {
            return Err(Error::new(ErrorKind::NotAFile, not_a_file).at(self.uri()));
        }

        let reader = self.provider.open_read(&self.inner).await?;
        let mut offset = 0;
        while offset < stat.size {
            let end = offset.saturating_add(transfer::CHUNK).min(stat.size);
            let chunk = reader.read(offset..end).await?;
            if chunk.is_empty() {
                break;
            }
            each(&chunk)?;
            offset += chunk.len() as u64;
        }

        if let Some(remote) = &self.remote {
            transfer::check_length(&remote.remote, &remote.inner, stat.size, offset)?;
        }
        Ok(offset)
    }

    /// The size of the file, refusing anything else.
    async fn file_size(&self) -> Result<u64> {
        let stat = self.provider.stat(&self.inner).await?;

        if !stat.is_file() {
            return Err(
                Error::new(ErrorKind::NotAFile, "Preview is available for files only.")
                    .at(self.uri()),
            );
        }

        Ok(stat.size)
    }

    /// What a transfer of the item will move: see [`transfer::count`].
    pub async fn count(&self, ctl: &TransferControl) -> Result<transfer::Counted> {
        transfer::count(&*self.provider, &self.inner, ctl).await
    }

    /// Adds what's below the item to `measured`, one stat for each item, as
    /// part of `job`: it pauses and stops at each item, a cancel doesn't
    /// wait for the server, and `report` hears the count every
    /// [`MEASURE_REPORT_EVERY`] items. An item that can't be read is counted
    /// as skipped. A server that sends nothing for [`listing::STALL`], or
    /// can't be reached, ends it.
    pub async fn measure(
        &self,
        job: &JobCtx,
        measured: &mut Measured,
        mut report: impl FnMut(&Measured, &str),
    ) -> Result<()> {
        let mut pending = vec![object::clean(&self.inner)];

        while let Some(inner) = pending.pop() {
            let uri = self.provider.uri(&inner);
            let at = Path::new(&uri);
            job.wait(Some(at)).await?;
            measured.processed_entries = measured.processed_entries.saturating_add(1);
            if measured.processed_entries % MEASURE_REPORT_EVERY == 1 {
                report(measured, &uri);
            }

            let stat = job
                .unless_cancelled(Some(at), within_stall(&uri, self.provider.stat(&inner)))
                .await;
            let stat = match stat {
                Ok(stat) => stat,
                Err(error) if ends_measuring(&error) => return Err(error),
                Err(_) => {
                    measured.skipped = measured.skipped.saturating_add(1);
                    continue;
                }
            };

            match stat.kind {
                EntryKind::Directory => {
                    measured.directories = measured.directories.saturating_add(1);
                    let mut names = Vec::new();
                    let listed = listing::pace(self.provider.list(&inner), &uri, |entries| {
                        names.extend(entries.into_iter().map(|entry| entry.name));
                        Ok(())
                    });
                    match job.unless_cancelled(Some(at), listed).await {
                        Ok(()) => {
                            pending.extend(names.iter().map(|name| object::join(&inner, name)));
                        }
                        Err(error) if ends_measuring(&error) => return Err(error),
                        Err(_) => measured.skipped = measured.skipped.saturating_add(1),
                    }
                }
                EntryKind::File => {
                    measured.files = measured.files.saturating_add(1);
                    measured.logical_bytes = measured.logical_bytes.saturating_add(stat.size);
                    measured.disk_bytes = measured.disk_bytes.saturating_add(stat.size);
                }
                _ => measured.skipped = measured.skipped.saturating_add(1),
            }
        }
        Ok(())
    }

    /// Downloads the remote file to a fresh temporary folder and returns
    /// where it went.
    pub async fn materialize(&self) -> Result<PathBuf> {
        let Some(remote) = &self.remote else {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "Only remote files are downloaded to open them.",
            )
            .at(self.uri()));
        };

        let details = self.details().await?;
        if details.kind == EntryKind::Directory {
            return Err(Error::new(
                ErrorKind::NotAFile,
                "Choose a file inside the remote volume.",
            )
            .at(self.uri()));
        }

        let folder = opened::new_folder(opened::Kind::Remote, details.size)?;

        let name = object::leaf(&remote.inner);
        let target = folder.join(if matches!(name.as_str(), "" | "." | "..") {
            "remote-file".to_string()
        } else {
            name
        });
        transfer::copy_down(
            self.provider(),
            remote,
            &target,
            true,
            &TransferControl::default(),
        )
        .await?;
        opened::private_file(&target)?;
        Ok(target)
    }
}

#[cfg(test)]
mod tests;
