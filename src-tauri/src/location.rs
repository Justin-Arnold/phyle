//! Where a path from the UI points: the local filesystem, an entry inside an
//! archive (`archive://<percent-encoded file>!/<inner path>`), or an item on a
//! remote (`remote://<remote id>/<path>`).

use std::path::PathBuf;

use crate::archive::ArchiveRef;
use crate::error::{Error, ErrorKind, Result};
use crate::remote::RemoteRef;

const REMOTE_SCHEME: &str = "remote://";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// A local path, as given: not trimmed and `~` not expanded.
    Local(PathBuf),
    Archive(ArchiveRef),
    Remote(RemoteRef),
}

impl Location {
    /// Reads `path`. A malformed archive or remote URI is a local path, as it
    /// has always been.
    pub fn parse(path: &str) -> Self {
        if let Some(archive) = ArchiveRef::parse(path) {
            return Self::Archive(archive);
        }

        if let Some(remote) = RemoteRef::parse(path) {
            return Self::Remote(remote);
        }

        Self::Local(PathBuf::from(path))
    }

    /// Reads `path` strictly: a path that starts with the remote scheme but
    /// names no remote is refused rather than read as a local path, so every
    /// caller agrees on what's remote.
    pub fn read(path: &str) -> Result<Self> {
        let location = Self::parse(path);
        if matches!(location, Self::Local(_)) && path.starts_with(REMOTE_SCHEME) {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "This remote path doesn't name a remote.",
            )
            .at(path));
        }
        Ok(location)
    }

    /// True when `path` parses as an archive entry.
    pub fn is_archive(path: &str) -> bool {
        ArchiveRef::parse(path).is_some()
    }

    /// True when `path` parses as a remote item: the scheme and a non-empty
    /// remote id. Allocates nothing.
    pub fn is_remote(path: &str) -> bool {
        path.strip_prefix(REMOTE_SCHEME).is_some_and(|rest| {
            let id = rest.split_once('/').map_or(rest, |(id, _)| id);
            !id.is_empty()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_archive_path_needs_the_prefix_a_separator_and_a_decodable_file() {
        for uri in [
            "archive:///tmp/a.zip!/",
            "archive:///tmp/a.zip!/inner/file.txt",
            "archive://relative.zip!/x",
            "archive:///tmp/not-an-archive.txt!/x",
            "archive:///tmp/a.zip!/!/",
        ] {
            assert!(Location::is_archive(uri), "{uri}");
        }

        for uri in [
            "/tmp/a.zip",
            "archive:///tmp/a.zip",
            "archive:///tmp/a.zip!",
            "ARCHIVE:///tmp/a.zip!/",
            "archive:/tmp/a.zip!/",
            "archive://!/x",
            "archive://%20%20!/x",
            "archive:///tmp/bad%zz.zip!/",
            "archive:///tmp/100%.zip!/",
            "archive:///tmp/a.zip!/../x",
            "remote://server/a.zip!/x",
            "",
        ] {
            assert!(!Location::is_archive(uri), "{uri}");
        }
    }

    #[test]
    fn reading_refuses_a_remote_path_that_names_no_remote() {
        for path in ["remote://", "remote:///a.txt"] {
            assert_eq!(
                Location::read(path).expect_err(path).kind,
                ErrorKind::InvalidInput
            );
            // Parsing keeps reading it as a local path, as it always has.
            assert!(matches!(Location::parse(path), Location::Local(_)));
        }
        assert!(matches!(
            Location::read("remote://nas/a.txt"),
            Ok(Location::Remote(_))
        ));
        assert!(matches!(
            Location::read("/tmp/wow!/file.txt"),
            Ok(Location::Local(_))
        ));
    }

    #[test]
    fn is_remote_agrees_with_parsing_a_remote_path() {
        for path in [
            "remote://nas/docs/a.txt",
            "remote://nas",
            "remote://nas/",
            "remote:///x",
            "remote://",
            "remote:/nas/x",
            "/home/remote://nas",
            "",
        ] {
            assert_eq!(
                Location::is_remote(path),
                RemoteRef::parse(path).is_some(),
                "{path}"
            );
        }
    }

    #[test]
    fn parse_sorts_paths_into_local_archive_and_remote() {
        assert!(matches!(
            Location::parse("archive:///srv/pack.zip!/docs/readme.txt"),
            Location::Archive(archive) if archive.inner() == "docs/readme.txt"
        ));
        assert!(matches!(
            Location::parse("remote://nas/docs"),
            Location::Remote(remote) if remote.remote == "nas" && remote.inner == "docs"
        ));
        assert_eq!(
            Location::parse(" ~/notes "),
            Location::Local(PathBuf::from(" ~/notes "))
        );
        assert_eq!(
            Location::parse("remote:///x"),
            Location::Local(PathBuf::from("remote:///x"))
        );
    }
}
