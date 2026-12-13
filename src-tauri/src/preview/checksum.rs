//! SHA-256 checksums of local and remote files, one at a time or as a pair.
//! A remote file is hashed as it's read, with nothing written to disk;
//! archive entries are refused.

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
const FILES_ONLY: &str = "Checksum comparison is available for files only.";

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

    let left = sum_of(remotes, &left_path).await?;
    let right = sum_of(remotes, &right_path).await?;
    Ok(ChecksumPair {
        algorithm: ALGORITHM.to_string(),
        left_path,
        right_path,
        equal: left.hex == right.hex,
        left_hash: left.hex,
        right_hash: right.hex,
        left_bytes: left.bytes,
        right_bytes: right.bytes,
    })
}

/// The SHA-256 of one file.
pub async fn checksum(remotes: &Remotes, path: String) -> Result<Checksum> {
    if Location::is_archive(&path) {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Checksum computation is available for local and remote files only.",
        ));
    }

    let sum = sum_of(remotes, &path).await?;

    Ok(Checksum {
        algorithm: ALGORITHM.to_string(),
        path,
        hash: sum.hex,
        bytes: sum.bytes,
    })
}

/// The checksum of the file at `path`: a local one, `~`-expanded, read on
/// the blocking pool, or a remote one hashed as it's read.
async fn sum_of(remotes: &Remotes, path: &str) -> Result<Sum> {
    match RemoteRef::parse(path) {
        Some(remote) => {
            let at = provider::open_remote(remotes, remote, Role::Transfer).await?;
            let mut hasher = Sha256::new();
            let bytes = at
                .read_each(FILES_ONLY, |chunk| {
                    hasher.update(chunk);
                    Ok(())
                })
                .await?;
            Ok(Sum {
                hex: format!("{:x}", hasher.finalize()),
                bytes,
            })
        }
        None => {
            let path = path.to_string();
            jobs::blocking(move || Sum::of(&paths::expand(&path)?)).await
        }
    }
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
            return Err(
                Error::new(ErrorKind::NotAFile, FILES_ONLY).at(path.to_string_lossy().into_owned())
            );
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
