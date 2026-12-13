//! Telling formats apart by file name, and the `archive://` URIs.

use std::path::Path;

use super::*;
use crate::archive::uri::{compose, decode};
use crate::archive::{ArchiveRef, PackFormat};
use crate::location::Location;

#[test]
fn from_path_knows_each_supported_suffix_case_insensitively() {
    let cases = [
        ("a.zip", PackFormat::Zip),
        ("A.ZIP", PackFormat::Zip),
        (".zip", PackFormat::Zip),
        ("a.tar", PackFormat::Tar),
        ("a.gz.tar", PackFormat::Tar),
        ("a.tar.gz", PackFormat::TarGz),
        ("a.Tar.Gz", PackFormat::TarGz),
        ("a.tgz", PackFormat::TarGz),
        ("a.tar.zst", PackFormat::TarZst),
        ("a.TZST", PackFormat::TarZst),
        ("a.7z", PackFormat::SevenZ),
        ("a.7Z", PackFormat::SevenZ),
        ("/tmp/folder.zip/", PackFormat::Zip),
    ];

    for (name, expected) in cases {
        assert_eq!(
            PackFormat::from_path(Path::new(name)),
            Some(expected),
            "{name}"
        );
    }
}

#[test]
fn from_path_rejects_unsupported_suffixes() {
    let unsupported = [
        "a.tar.bz2",
        "a.tbz2",
        "a.tar.xz",
        "a.txz",
        "a.gz",
        "a.zst",
        "a.bz2",
        "a.xz",
        "a.rar",
        "a.jar",
        "a.zip.part",
        "zip",
        "tar",
        "a.7z.001",
        "",
        "/",
    ];

    for name in unsupported {
        assert_eq!(PackFormat::from_path(Path::new(name)), None, "{name}");
    }
}

#[test]
fn archive_uri_percent_encodes_the_archive_path_but_not_the_inner_path() {
    let archive = Path::new("/tmp/my files/100% done!#1/ü.zip");
    let uri = compose(archive, "dir one/ünï #2/file!.txt");

    assert_eq!(
        uri,
        "archive:///tmp/my%20files/100%25%20done%21%231/%C3%BC.zip!/dir one/ünï #2/file!.txt"
    );
    assert_eq!(
        ArchiveRef::parse(&uri),
        Some(ArchiveRef {
            file: archive.to_path_buf(),
            inner: "dir one/ünï #2/file!.txt".to_string(),
        })
    );
    assert_eq!(
        root_uri(Path::new("/tmp/a b~c_d-e.f.zip")),
        "archive:///tmp/a%20b~c_d-e.f.zip!/"
    );
    assert_eq!(root_uri(Path::new("/tmp/a.zip")), "archive:///tmp/a.zip!/");
}

#[test]
fn archive_uri_round_trips_awkward_archive_and_inner_paths() {
    let cases = [
        ("/tmp/plain.zip", ""),
        ("/tmp/plain.zip", "folder/sub folder/file.txt"),
        ("/tmp/odd!/name.zip", "a!/b"),
        ("/tmp/per%cent.7z", "100%/x%41"),
        ("/tmp/hash#tag.tar", "#/#"),
        ("relative/a b.tar.gz", "deep/er/est"),
        ("/tmp/日本語 アーカイブ.tar.zst", "フォルダ/ファイル.txt"),
        ("/tmp/semi;colon?query=1&x.zip", "q?a=1&b#frag"),
    ];

    for (archive, inner) in cases {
        let uri = compose(Path::new(archive), inner);
        assert_eq!(
            ArchiveRef::parse(&uri),
            Some(ArchiveRef {
                file: PathBuf::from(archive),
                inner: inner.to_string(),
            }),
            "round trip of {archive} / {inner} via {uri}"
        );
        assert!(Location::is_archive(&uri), "{uri}");
    }

    assert_eq!(
        compose(Path::new("/tmp/odd!/name.zip"), "a!/b"),
        "archive:///tmp/odd%21/name.zip!/a!/b"
    );
    assert_eq!(
        compose(Path::new("/tmp/per%cent.7z"), "100%/x%41"),
        "archive:///tmp/per%25cent.7z!/100%/x%41"
    );
}

#[test]
fn archive_uri_inner_paths_are_normalized() {
    let archive = Path::new("/tmp/a.zip");
    let root = root_uri(archive);

    assert_eq!(compose(archive, "/a//b/./c/"), format!("{root}a/b/c"));
    assert_eq!(compose(archive, "a\\b\\c"), format!("{root}a/b/c"));
    assert_eq!(
        compose(archive, "  spaced  / name "),
        format!("{root}spaced/name")
    );
    assert_eq!(compose(archive, "../escape"), format!("{root}../escape"));
    assert_eq!(compose(archive, "a/../b"), format!("{root}a/../b"));
    assert_eq!(ArchiveRef::parse(&compose(archive, "a/../b")), None);

    let entry = |inner: &str| ArchiveRef {
        file: PathBuf::from("/tmp/a.zip"),
        inner: inner.to_string(),
    };
    assert_eq!(
        ArchiveRef::parse("archive:///tmp/a.zip!/./a//b/"),
        Some(entry("a/b"))
    );
    assert_eq!(
        ArchiveRef::parse("archive:///tmp/a.zip!/a\\b"),
        Some(entry("a/b"))
    );
    assert_eq!(
        ArchiveRef::parse("archive:///tmp/a.zip!/a%20b"),
        Some(entry("a%20b")),
        "inner paths are not percent-decoded"
    );
    assert_eq!(ArchiveRef::parse("archive:///tmp/a.zip!/../escape"), None);
    assert_eq!(ArchiveRef::parse("archive:///tmp/a.zip!/a/../b"), None);
}

#[test]
fn decode_returns_none_for_malformed_escapes() {
    assert_eq!(decode("plain"), Some("plain".to_string()));
    assert_eq!(decode(""), Some(String::new()));
    assert_eq!(decode("a%20b"), Some("a b".to_string()));
    assert_eq!(decode("%c3%a9"), Some("é".to_string()));
    assert_eq!(decode("%C3%A9"), Some("é".to_string()));
    assert_eq!(decode("%2f%2F"), Some("//".to_string()));
    assert_eq!(decode("100%25"), Some("100%".to_string()));
    assert_eq!(decode("a+b"), Some("a+b".to_string()));
    assert_eq!(decode("ü raw"), Some("ü raw".to_string()));

    for malformed in [
        "%", "%4", "abc%", "abc%4", "%zz", "%g0", "%0g", "%%41", "% 1",
    ] {
        assert_eq!(decode(malformed), None, "{malformed}");
    }

    assert_eq!(decode("%FF"), None, "lone byte is not UTF-8");
    assert_eq!(decode("%C3"), None, "truncated UTF-8 sequence");
    assert_eq!(decode("%00"), Some("\0".to_string()));
}
