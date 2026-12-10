//! Media previews: a whole media file read into memory (up to 128 MiB), or a
//! URL on the local media server that streams it with range requests.

mod http;
mod mime;
mod remote;
mod server;

use std::fs;
use std::path::Path;

use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::paths;
use crate::provider::{self, Role};
use crate::remote::{RemoteRef, Remotes};

pub use server::MediaServer;

use remote::RemoteFile;
use server::MediaFile;

/// The most a media preview reads.
const BYTES_MAX: u64 = 128 * 1024 * 1024;

/// A whole media file, up to `max_bytes` (128 MiB by default).
pub async fn bytes(remotes: &Remotes, path: String, max_bytes: Option<u64>) -> Result<Vec<u8>> {
    let requested = max_bytes.unwrap_or(BYTES_MAX);

    if let Some(remote) = RemoteRef::parse(&path) {
        let head = provider::open_remote(remotes, remote, Role::Browse)
            .await?
            .read_whole(limit(requested), || Ok(()))
            .await?;

        if head.truncated {
            return Err(too_large(path));
        }

        return Ok(head.bytes);
    }

    jobs::blocking(move || read_whole(&path, requested)).await
}

/// A `http://127.0.0.1` URL the webview can stream `path` from. A file on a
/// remote is read through the remote's provider as it's played, or in place
/// when the remote is a folder on this machine.
pub async fn stream_url(server: &MediaServer, remotes: &Remotes, path: String) -> Result<String> {
    if let Some(remote) = RemoteRef::parse(&path) {
        let remote_id = remote.remote.clone();
        let at = provider::open_remote(remotes, remote.clone(), Role::Browse).await?;
        if let Some(local) = at.provider().local_path(at.inner()) {
            return server.publish(MediaFile::on_disk(remote_id, local));
        }

        let stat = at
            .provider()
            .stat(at.inner())
            .await
            .map_err(|error| error.at(remote.uri()))?;
        if !stat.is_file() {
            return Err(not_a_file_at(remote.uri()));
        }
        let file = RemoteFile::new(remotes.opener(&remote_id)?, remote, stat.size);
        return server.publish(MediaFile::remote(remote_id, file));
    }

    server.publish(MediaFile::local(paths::expand(&path)?))
}

/// The requested limit, kept between 1 MiB and 128 MiB.
fn limit(requested: u64) -> u64 {
    requested.clamp(1024 * 1024, BYTES_MAX)
}

/// A whole local media file, refused when bigger than the limit.
fn read_whole(path: &str, max_bytes: u64) -> Result<Vec<u8>> {
    let path = paths::expand(path)?;
    let metadata = fs::metadata(&path)
        .map_err(|error| Error::io("Unable to read media preview metadata", &path, error))?;

    if !metadata.is_file() {
        return Err(not_a_file(&path));
    }

    if metadata.len() > limit(max_bytes) {
        return Err(too_large(path.to_string_lossy().into_owned()));
    }

    fs::read(&path).map_err(|error| Error::io("Unable to read media preview", &path, error))
}

fn not_a_file(path: &Path) -> Error {
    not_a_file_at(path.to_string_lossy().into_owned())
}

fn not_a_file_at(path: String) -> Error {
    Error::new(
        ErrorKind::NotAFile,
        "Media preview is available for files only.",
    )
    .at(path)
}

fn too_large(path: String) -> Error {
    Error::new(
        ErrorKind::TooLarge,
        "This media file is too large for inline preview.",
    )
    .at(path)
}

#[cfg(test)]
mod tests;
