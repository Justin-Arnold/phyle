//! Where a path from the UI points: the local filesystem, an entry inside an
//! archive (`archive://<percent-encoded file>!/<inner path>`), or an item on a
//! remote (`remote://<remote id>/<path>`).

use std::path::PathBuf;

use crate::archive::ArchiveRef;
use crate::remote::RemotePath;

const REMOTE_SCHEME: &str = "remote://";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    /// A local path, as given: not trimmed and `~` not expanded.
    Local(PathBuf),
    Archive(ArchiveRef),
    Remote(RemotePath),
}

impl Location {
    /// Reads `path`. A malformed archive or remote URI is a local path, as it
    /// has always been.
    pub fn parse(path: &str) -> Self {
        if let Some(archive) = ArchiveRef::parse(path) {
            return Self::Archive(archive);
        }

        if let Some(remote) = RemotePath::parse(path) {
            return Self::Remote(remote);
        }

        Self::Local(PathBuf::from(path))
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

    /// True when `path` merely starts with the remote scheme, well formed or
    /// not.
    pub fn has_remote_scheme(path: &str) -> bool {
        path.starts_with(REMOTE_SCHEME)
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
                RemotePath::parse(path).is_some(),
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
            Location::Remote(remote) if remote.remote_id == "nas" && remote.path == "docs"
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
