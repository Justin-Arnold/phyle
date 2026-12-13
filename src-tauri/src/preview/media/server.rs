//! The media server's state: the loopback listener, started on first use,
//! and the files it serves by id. At most 256 files are registered; the
//! oldest go first.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::error::{Error, ErrorKind, Result};
use crate::paths;

use super::remote::RemoteFile;
use super::{http, mime, not_a_file};

/// How many files are served at once.
const MAX_FILES: usize = 256;

/// A file the server streams.
#[derive(Debug, Clone)]
pub(super) struct MediaFile {
    pub source: Source,
    /// The remote the file is on. Releasing that remote stops serving it.
    remote: Option<String>,
    /// Where a Matroska file's subtitle track types are, read by the first
    /// request that sends bytes.
    pub subtitles: Arc<OnceLock<Vec<u64>>>,
}

/// Where a served file's bytes come from.
#[derive(Debug, Clone)]
pub(super) enum Source {
    /// A file on this machine, read in place.
    Local(PathBuf),
    /// A file on a remote, read through its provider.
    Remote(Arc<RemoteFile>),
}

impl MediaFile {
    pub(super) fn local(path: PathBuf) -> Self {
        Self {
            source: Source::Local(path),
            remote: None,
            subtitles: Arc::default(),
        }
    }

    /// A file on the remote `remote_id` that's a folder on this machine,
    /// read in place.
    pub(super) fn on_disk(remote_id: String, path: PathBuf) -> Self {
        Self {
            source: Source::Local(path),
            remote: Some(remote_id),
            subtitles: Arc::default(),
        }
    }

    /// A file on the remote `remote_id`, read through its provider.
    pub(super) fn remote(remote_id: String, file: Arc<RemoteFile>) -> Self {
        Self {
            source: Source::Remote(file),
            remote: Some(remote_id),
            subtitles: Arc::default(),
        }
    }

    /// The file's name, whose extension says what kind of media it is.
    pub(super) fn name(&self) -> &Path {
        match &self.source {
            Source::Local(path) => path,
            Source::Remote(file) => file.name(),
        }
    }

    /// The file's path or URI, for messages.
    pub(super) fn describe(&self) -> String {
        match &self.source {
            Source::Local(path) => path.display().to_string(),
            Source::Remote(file) => file.uri(),
        }
    }
}

/// The registered files by id, and their ids oldest first.
#[derive(Debug, Default)]
pub(super) struct Registry {
    pub files: HashMap<String, MediaFile>,
    pub order: VecDeque<String>,
}

impl Registry {
    pub(super) fn get(&self, id: &str) -> Option<&MediaFile> {
        self.files.get(id)
    }

    /// Registers `file` as `id`, returning the oldest files dropped to stay
    /// within the limit.
    fn insert(&mut self, id: String, file: MediaFile) -> Vec<MediaFile> {
        self.files.insert(id.clone(), file);
        self.order.push_back(id);
        let mut dropped = Vec::new();

        while self.order.len() > MAX_FILES {
            if let Some(file) = self
                .order
                .pop_front()
                .and_then(|oldest| self.files.remove(&oldest))
            {
                dropped.push(file);
            }
        }

        dropped
    }

    /// Unregisters the files from the remotes in `remote_ids`.
    fn release(&mut self, remote_ids: &HashSet<String>) -> Vec<MediaFile> {
        let ids = self
            .files
            .iter()
            .filter(|(_, file)| {
                file.remote
                    .as_ref()
                    .is_some_and(|remote| remote_ids.contains(remote))
            })
            .map(|(id, _)| id.clone())
            .collect::<HashSet<_>>();
        self.order.retain(|id| !ids.contains(id));

        ids.iter().filter_map(|id| self.files.remove(id)).collect()
    }
}

/// Where the server listens, and the token every URL must carry.
#[derive(Debug, Clone)]
pub(super) struct Endpoint {
    pub port: u16,
    pub token: String,
}

/// An archive file's size and modified time, which tell whether copies made
/// from it are still what it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stamp(u64, Option<std::time::SystemTime>);

impl Stamp {
    pub(super) fn of(archive: &Path) -> Result<Self> {
        let metadata = fs::metadata(archive)
            .map_err(|error| Error::io("Unable to read archive metadata", archive, error))?;
        Ok(Self(metadata.len(), metadata.modified().ok()))
    }
}

/// The media server. Clones share the same server and files.
#[derive(Clone, Default)]
pub struct MediaServer {
    pub(super) endpoint: Arc<Mutex<Option<Endpoint>>>,
    pub(super) registry: Arc<Mutex<Registry>>,
    /// Copies of files inside archives, by the entry's URI, with the stamp
    /// of the archive they came from.
    copies: Arc<Mutex<HashMap<String, (Stamp, PathBuf)>>>,
}

impl MediaServer {
    /// The copy kept for the archive entry `key`, while it's there and its
    /// archive is as `stamp` says.
    pub(super) fn copy_of(&self, key: &str, stamp: &Stamp) -> Option<PathBuf> {
        let copies = self.copies.lock().ok()?;
        let (kept, path) = copies.get(key)?;
        (kept == stamp && path.is_file()).then(|| path.clone())
    }

    /// Keeps `path` as the copy of the archive entry `key`. At most
    /// [`MAX_FILES`] are kept; the copies themselves stay on disk until the
    /// next start clears them.
    pub(super) fn keep_copy(&self, key: String, stamp: Stamp, path: PathBuf) {
        if let Ok(mut copies) = self.copies.lock() {
            if copies.len() >= MAX_FILES {
                copies.clear();
            }
            copies.insert(key, (stamp, path));
        }
    }

    /// Registers `file` and returns its URL, starting the server if needed.
    /// A remote file must already be known to be a file.
    pub(super) fn publish(&self, file: MediaFile) -> Result<String> {
        if let Source::Local(path) = &file.source {
            let metadata = fs::metadata(path)
                .map_err(|error| Error::io("Unable to read media metadata", path, error))?;

            if !metadata.is_file() {
                return Err(not_a_file(path));
            }
        }

        let endpoint = self.endpoint()?;
        let id = paths::nonce(32);
        let url = format!(
            "http://127.0.0.1:{}/media/{}/{id}/preview{}",
            endpoint.port,
            endpoint.token,
            mime::url_suffix(file.name()),
        );

        self.register(id, file)?;
        Ok(url)
    }

    /// Registers `file` as `id`.
    pub(super) fn register(&self, id: String, file: MediaFile) -> Result<()> {
        let dropped = self
            .registry
            .lock()
            .map_err(|_| server_error("Unable to register media stream."))?
            .insert(id, file);

        // Dropped outside the lock: a remote file's reader closes as it goes.
        drop(dropped);
        Ok(())
    }

    /// The running server's endpoint, starting it on first use.
    fn endpoint(&self) -> Result<Endpoint> {
        let mut endpoint = self
            .endpoint
            .lock()
            .map_err(|_| server_error("Unable to start media stream server."))?;

        if let Some(running) = endpoint.as_ref() {
            return Ok(running.clone());
        }

        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|error| {
            server_error(format!("Unable to start media stream server: {error}"))
        })?;
        let port = listener
            .local_addr()
            .map_err(|error| {
                server_error(format!(
                    "Unable to read media stream server address: {error}"
                ))
            })?
            .port();
        let token = paths::nonce(32);

        http::serve(listener, token.clone(), self.registry.clone());
        Ok(endpoint.insert(Endpoint { port, token }).clone())
    }

    /// Forgets the streams of files from the remotes in `remote_ids`,
    /// returning how many went. A request already under way carries on.
    pub fn release_remotes(&self, remote_ids: &HashSet<String>) -> Result<usize> {
        if remote_ids.is_empty() {
            return Ok(0);
        }

        let released = self
            .registry
            .lock()
            .map_err(|_| server_error("Unable to release media stream entries."))?
            .release(remote_ids);
        Ok(released.len())
    }
}

fn server_error(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::MediaServer, message)
}

#[cfg(test)]
mod tests;
