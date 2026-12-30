//! Tests for classifying a pair of files.

use super::*;

#[test]
fn compare_classify_files_uses_a_two_second_mtime_window() {
    let meta = |size: u64, secs: Option<u64>| Meta {
        is_dir: false,
        is_link: false,
        size: Some(size),
        modified_at: secs,
    };

    assert_eq!(
        meta(1, Some(10))
            .against(&meta(1, Some(12)))
            .map(Status::as_str),
        None
    );
    assert_eq!(
        meta(1, Some(12))
            .against(&meta(1, Some(10)))
            .map(Status::as_str),
        None
    );
    assert_eq!(
        meta(1, Some(13))
            .against(&meta(1, Some(10)))
            .map(Status::as_str),
        Some("left_newer")
    );
    assert_eq!(
        meta(1, Some(10))
            .against(&meta(1, Some(13)))
            .map(Status::as_str),
        Some("right_newer")
    );
    assert_eq!(
        meta(1, Some(10))
            .against(&meta(2, Some(12)))
            .map(Status::as_str),
        Some("differs")
    );
    assert_eq!(
        meta(1, None).against(&meta(1, None)).map(Status::as_str),
        Some("differs")
    );
    assert_eq!(
        meta(1, Some(10))
            .against(&meta(1, None))
            .map(Status::as_str),
        Some("differs")
    );
}

#[test]
fn file_identity_is_preserved_when_collecting_names_for_comparison() {
    use crate::backend::scratch::Scratch;
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let root = Scratch::new("compare-identity");
    fs::write(root.join(OsStr::from_bytes(b"doc-\xff")), b"untouched").unwrap();
    assert!(children(&root, true).is_empty());
    fs::write(root.join("doc-�"), b"real").unwrap();
    assert_eq!(children(&root, true)["doc-�"].size, Some(4));
}
