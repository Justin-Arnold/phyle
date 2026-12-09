//! SHA-256 checksums of local and remote files, one at a time or as a pair.
//! A remote file is downloaded first; archive entries are refused.

use std::fs::{self, File};
use std::io;
use std::path::Path;

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::location::Location;
use crate::paths;
use crate::provider::{self, Role};
use crate::remote::{RemoteRef, Remotes};

const ALGORITHM: &str = "SHA-256";

/// Two files' checksums, and whether they match.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ChecksumPair {
    pub algorithm: String,
    pub left_path: String,
    pub right_path: String,
    pub left_hash: String,
    pub right_hash: String,
    pub left_bytes: u64,
    pub right_bytes: u64,
    pub equal: bool,
}

/// One file's checksum.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Checksum {
    pub algorithm: String,
    pub path: String,
    pub hash: String,
    pub bytes: u64,
}

/// The SHA-256 of two files, and whether they match.
pub async fn checksum_pair(
    remotes: &Remotes,
    left_path: String,
    right_path: String,
) -> Result<ChecksumPair> {
    if Location::is_archive(&left_path) || Location::is_archive(&right_path) {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Checksum comparison is available for local and remote files only.",
        ));
    }

    let left = local_copy(remotes, &left_path).await?;
    let right = local_copy(remotes, &right_path).await?;
    let mut pair = jobs::blocking(move || compare(&left, &right)).await?;
    pair.left_path = left_path;
    pair.right_path = right_path;
    Ok(pair)
}

/// The SHA-256 of one file.
pub async fn checksum(remotes: &Remotes, path: String) -> Result<Checksum> {
    if Location::is_archive(&path) {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Checksum computation is available for local and remote files only.",
        ));
    }

    let local = local_copy(remotes, &path).await?;
    let sum = jobs::blocking(move || Sum::of(&paths::expand(&local)?)).await?;

    Ok(Checksum {
        algorithm: ALGORITHM.to_string(),
        path,
        hash: sum.hex,
        bytes: sum.bytes,
    })
}

/// `path` itself, or for a remote file the path of its downloaded copy.
async fn local_copy(remotes: &Remotes, path: &str) -> Result<String> {
    match RemoteRef::parse(path) {
        Some(remote) => Ok(provider::open_remote(remotes, remote, Role::Transfer)
            .await?
            .materialize()
            .await?
            .to_string_lossy()
            .into_owned()),
        None => Ok(path.to_string()),
    }
}

/// The checksums of two local files, both paths `~`-expanded first.
fn compare(left: &str, right: &str) -> Result<ChecksumPair> {
    let left = paths::expand(left)?;
    let right = paths::expand(right)?;
    let left_sum = Sum::of(&left)?;
    let right_sum = Sum::of(&right)?;

    Ok(ChecksumPair {
        algorithm: ALGORITHM.to_string(),
        left_path: left.to_string_lossy().into_owned(),
        right_path: right.to_string_lossy().into_owned(),
        equal: left_sum.hex == right_sum.hex,
        left_hash: left_sum.hex,
        right_hash: right_sum.hex,
        left_bytes: left_sum.bytes,
        right_bytes: right_sum.bytes,
    })
}

/// A file's SHA-256 in lowercase hex, and how many bytes were hashed.
#[derive(Debug, PartialEq, Eq)]
struct Sum {
    hex: String,
    bytes: u64,
}

impl Sum {
    fn of(path: &Path) -> Result<Self> {
        let metadata = fs::metadata(path)
            .map_err(|error| Error::io("Unable to read checksum metadata", path, error))?;

        if !metadata.is_file() {
            return Err(Error::new(
                ErrorKind::NotAFile,
                "Checksum comparison is available for files only.",
            )
            .at(path.to_string_lossy().into_owned()));
        }

        let unreadable = |error: io::Error| Error::io("Unable to read file checksum", path, error);
        let mut file = File::open(path).map_err(unreadable)?;
        let mut hasher = Sha256::new();
        let bytes = io::copy(&mut file, &mut hasher).map_err(unreadable)?;

        Ok(Self {
            hex: format!("{:x}", hasher.finalize()),
            bytes,
        })
    }
}

#[cfg(test)]
mod tests;
