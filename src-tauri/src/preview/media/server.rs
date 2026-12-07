//! The media server's state: the loopback listener, started on first use,
//! and the files it serves by id. At most 256 files are registered; the
//! oldest go first, and a dropped download of a remote file is deleted.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::error::{Error, ErrorKind, Result};
use crate::paths;

use super::{http, mime, not_a_file};

/// How many files are served at once.
const MAX_FILES: usize = 256;

/// A file the server streams.
#[derive(Debug, Clone)]
pub(super) struct MediaFile {
    pub path: PathBuf,
    /// The remote the file is on. Releasing that remote stops serving it.
    remote: Option<String>,
    /// The download's folder, deleted when the file is dropped.
    scratch: Option<PathBuf>,
}

impl MediaFile {
    pub(super) fn local(path: PathBuf) -> Self {
        Self {
            path,
            remote: None,
            scratch: None,
        }
    }

    /// A file on the remote `remote_id`, read in place through the remote's
    /// mount on this machine. Nothing is deleted when it's dropped.
    pub(super) fn mounted(remote_id: String, path: PathBuf) -> Self {
        Self {
            path,
            remote: Some(remote_id),
            scratch: None,
        }
    }

    /// A file downloaded from the remote `remote_id` into a folder of its own.
    pub(super) fn downloaded(remote_id: String, path: PathBuf) -> Self {
        Self {
            scratch: path.parent().map(Path::to_path_buf),
            path,
            remote: Some(remote_id),
        }
    }

    /// Deletes the download's folder, but only one inside the folder remote
    /// files are opened into.
    fn discard(self) {
        if let Some(scratch) = self
            .scratch
            .filter(|folder| folder.starts_with(scratch_base()))
        {
            let _ = fs::remove_dir_all(scratch);
        }
    }
}

/// Where the remote area downloads files to open them; it must stay the same
/// folder `remote/` uses.
pub(super) fn scratch_base() -> PathBuf {
    std::env::temp_dir().join("phyle-remote-open")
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

/// The media server. Clones share the same server and files.
#[derive(Clone, Default)]
pub struct MediaServer {
    pub(super) endpoint: Arc<Mutex<Option<Endpoint>>>,
    pub(super) registry: Arc<Mutex<Registry>>,
}

impl MediaServer {
    /// Registers `file` and returns its URL, starting the server if needed.
    pub(super) fn publish(&self, file: MediaFile) -> Result<String> {
        let metadata = fs::metadata(&file.path)
            .map_err(|error| Error::io("Unable to read media metadata", &file.path, error))?;

        if !metadata.is_file() {
            return Err(not_a_file(&file.path));
        }

        let endpoint = self.endpoint()?;
        let id = paths::nonce(32);
        let url = format!(
            "http://127.0.0.1:{}/media/{}/{id}/preview{}",
            endpoint.port,
            endpoint.token,
            mime::url_suffix(&file.path),
        );

        self.register(id, file)?;
        Ok(url)
    }

    /// Registers `file` as `id`, deleting any download dropped to make room.
    pub(super) fn register(&self, id: String, file: MediaFile) -> Result<()> {
        let dropped = self
            .registry
            .lock()
            .map_err(|_| server_error("Unable to register media stream."))?
            .insert(id, file);

        dropped.into_iter().for_each(MediaFile::discard);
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

    /// Forgets the streams of files from the remotes in `remote_ids` and
    /// deletes any downloads among them, returning how many went.
    pub fn release_remotes(&self, remote_ids: &HashSet<String>) -> Result<usize> {
        if remote_ids.is_empty() {
            return Ok(0);
        }

        let released = self
            .registry
            .lock()
            .map_err(|_| server_error("Unable to release media stream entries."))?
            .release(remote_ids);
        let count = released.len();

        released.into_iter().for_each(MediaFile::discard);
        Ok(count)
    }
}

fn server_error(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::MediaServer, message)
}

#[cfg(test)]
mod tests;
