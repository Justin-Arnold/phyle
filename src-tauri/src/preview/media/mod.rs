//! Media previews: a whole media file read into memory (up to 128 MiB), or a
//! URL on the local media server that streams it with range requests.

mod http;
mod mime;
mod server;

use std::fs;
use std::path::Path;

use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::paths;
use crate::remote::{RemotePath, Remotes};

pub use server::MediaServer;

use server::MediaFile;

/// The most a media preview reads.
const BYTES_MAX: u64 = 128 * 1024 * 1024;

/// A whole media file, up to `max_bytes` (128 MiB by default).
pub async fn bytes(remotes: &Remotes, path: String, max_bytes: Option<u64>) -> Result<Vec<u8>> {
    let requested = max_bytes.unwrap_or(BYTES_MAX);

    if let Some(remote) = RemotePath::parse(&path) {
        let limit = limit(requested);
        let head = remotes.read_head(remote, limit).await?;

        if head.total_bytes > limit {
            return Err(too_large(path));
        }

        return Ok(head.bytes);
    }

    jobs::blocking(move || read_whole(&path, requested)).await
}

/// A `http://127.0.0.1` URL the webview can stream `path` from. A file on a
/// remote mounted on this machine, such as an SMB share, is read where it
/// is; one on any other remote is downloaded first.
pub async fn stream_url(server: &MediaServer, remotes: &Remotes, path: String) -> Result<String> {
    if let Some(remote) = RemotePath::parse(&path) {
        let remote_id = remote.remote_id.clone();
        if let Some(mounted) = remotes.local_path(&remote)? {
            return server.publish(MediaFile::mounted(remote_id, mounted));
        }
        let download = remotes.materialize(remote).await?;
        return server.publish(MediaFile::downloaded(remote_id, download));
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
    Error::new(
        ErrorKind::NotAFile,
        "Media preview is available for files only.",
    )
    .at(path.to_string_lossy().into_owned())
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
