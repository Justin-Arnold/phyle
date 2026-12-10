//! Remote files the media server reads through their provider, a piece at a
//! time, so a video plays and seeks without being downloaded first. The
//! reader a request leaves is kept a little while for the next: a player's
//! requests for one file follow each other, and opening a remote file costs
//! a round trip.

use std::fmt;
use std::io::{self, Write};
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use crate::error::Result;
use crate::provider::{object, Provider, ReadFile, Role};
use crate::remote::{Opener, RemoteRef};

/// How long a reader no request is using is kept.
#[cfg(not(test))]
const KEEP: Duration = Duration::from_secs(15);
#[cfg(test)]
pub(super) const KEEP: Duration = Duration::from_millis(300);

/// The most read at once.
const PIECE: u64 = 256 * 1024;

/// Reaches the provider a remote file is read through.
#[async_trait]
pub(super) trait Reach: Send + Sync {
    async fn provider(&self) -> Result<Arc<dyn Provider>>;
}

/// Reads go through the remote's transfer connection, so a playing video
/// never holds up browsing.
#[async_trait]
impl Reach for Opener {
    async fn provider(&self) -> Result<Arc<dyn Provider>> {
        self.connect(Role::Transfer).await
    }
}

/// A file on a remote, as the media server serves it.
pub(super) struct RemoteFile {
    reach: Box<dyn Reach>,
    at: RemoteRef,
    name: PathBuf,
    /// The file's length when it was published.
    pub size: u64,
    kept: Mutex<Kept>,
}

#[derive(Default)]
struct Kept {
    reader: Option<Box<dyn ReadFile>>,
    /// Counts the readers kept, so a timer only drops the one it was set for.
    turn: u64,
}

impl fmt::Debug for RemoteFile {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("RemoteFile")
            .field("uri", &self.at.uri())
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl RemoteFile {
    pub(super) fn new(reach: impl Reach + 'static, at: RemoteRef, size: u64) -> Arc<Self> {
        Arc::new(Self {
            reach: Box::new(reach),
            name: PathBuf::from(object::leaf(&at.inner)),
            at,
            size,
            kept: Mutex::default(),
        })
    }

    /// The file's name, whose extension says what kind of media it is.
    pub(super) fn name(&self) -> &Path {
        &self.name
    }

    pub(super) fn uri(&self) -> String {
        self.at.uri()
    }

    /// The kept reader, or a new one.
    pub(super) async fn reader(&self) -> Result<Box<dyn ReadFile>> {
        let kept = self
            .kept
            .lock()
            .ok()
            .and_then(|mut kept| kept.reader.take());
        match kept {
            Some(reader) => Ok(reader),
            None => {
                let provider = self.reach.provider().await?;
                provider
                    .open_read(&self.at.inner)
                    .await
                    .map_err(|error| error.at(self.uri()))
            }
        }
    }

    /// Keeps `reader` for the next request, for [`KEEP`]. When a request
    /// that ran alongside already kept its own, that one stays instead.
    pub(super) fn keep(self: &Arc<Self>, reader: Box<dyn ReadFile>) {
        let turn = {
            let Ok(mut kept) = self.kept.lock() else {
                return;
            };
            if kept.reader.is_some() {
                return;
            }
            kept.reader = Some(reader);
            kept.turn += 1;
            kept.turn
        };
        let file = Arc::downgrade(self);
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(KEEP).await;
            if let Some(file) = file.upgrade() {
                file.forget(turn);
            }
        });
    }

    /// Drops the kept reader if it's still the one kept at `turn`.
    fn forget(&self, turn: u64) {
        let reader = self
            .kept
            .lock()
            .ok()
            .filter(|kept| kept.turn == turn)
            .and_then(|mut kept| kept.reader.take());
        drop(reader);
    }
}

/// Writes the bytes in `span` from `reader` to `out`, a piece at a time.
pub(super) async fn copy(
    reader: &dyn ReadFile,
    span: RangeInclusive<u64>,
    out: &mut impl Write,
) -> io::Result<()> {
    let end = span.end() + 1;
    let mut at = *span.start();

    while at < end {
        let bytes = reader
            .read(at..end.min(at + PIECE))
            .await
            .map_err(|error| io::Error::other(error.message))?;
        if bytes.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "The file ended before the range did.",
            ));
        }
        out.write_all(&bytes)?;
        at += bytes.len() as u64;
    }

    Ok(())
}
