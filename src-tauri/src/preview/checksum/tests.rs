//! Tests of checksums: known SHA-256 values, pairs, and the errors for
//! folders and missing files.

use std::path::PathBuf;

use super::*;

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("phyle-preview-{label}-{}", paths::nonce(10)));
    fs::create_dir_all(&root).expect("create preview test root");
    root
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn sum(hex: &str, bytes: u64) -> Sum {
    Sum {
        hex: hex.to_string(),
        bytes,
    }
}

#[test]
fn checksum_of_abc_is_the_known_sha256() {
    let root = temp_root("checksum");
    let abc = root.join("abc.txt");
    let empty = root.join("empty.txt");
    fs::write(&abc, "abc").expect("write abc");
    fs::write(&empty, "").expect("write empty");

    assert_eq!(
        Sum::of(&abc).expect("hash abc"),
        sum(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            3
        )
    );
    assert_eq!(
        Sum::of(&empty).expect("hash empty"),
        sum(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            0
        )
    );

    let folder_error = Sum::of(&root).expect_err("folders have no checksum");
    assert_eq!(folder_error.kind, ErrorKind::NotAFile);
    assert_eq!(
        folder_error.message,
        "Checksum comparison is available for files only."
    );
    assert_eq!(folder_error.path, Some(path_str(&root)));

    let missing_error = Sum::of(&root.join("missing")).expect_err("missing file");
    assert_eq!(missing_error.kind, ErrorKind::Io);
    assert!(missing_error
        .message
        .starts_with("Unable to read checksum metadata: "));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn comparing_checksums_reports_both_hashes_sizes_and_equality() {
    let root = temp_root("compare-checksums");
    let left = root.join("left.txt");
    let same = root.join("same.txt");
    let different = root.join("different.txt");
    fs::write(&left, "abc").expect("write left");
    fs::write(&same, "abc").expect("write same");
    fs::write(&different, "abd").expect("write different");

    let remotes = Remotes::default();
    let compare = |left: &str, right: &str| {
        tauri::async_runtime::block_on(checksum_pair(&remotes, left.into(), right.into()))
    };
    let equal = compare(&path_str(&left), &path_str(&same)).expect("compare equal files");
    assert_eq!(equal.algorithm, "SHA-256");
    assert_eq!(equal.left_path, path_str(&left));
    assert_eq!(equal.right_path, path_str(&same));
    assert_eq!(
        equal.left_hash,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(equal.right_hash, equal.left_hash);
    assert_eq!((equal.left_bytes, equal.right_bytes), (3, 3));
    assert!(equal.equal);

    let unequal =
        compare(&path_str(&left), &path_str(&different)).expect("compare different files");
    assert_eq!(
        unequal.right_hash,
        "a52d159f262b2c6ddb724a61840befc36eb30c88877a4030b65cbe86298449c9"
    );
    assert_eq!((unequal.left_bytes, unequal.right_bytes), (3, 3));
    assert!(!unequal.equal);

    let trimmed =
        compare(&format!("  {}  ", path_str(&left)), &path_str(&same)).expect("paths are trimmed");
    assert!(trimmed.equal);

    let error =
        compare(&path_str(&left), &path_str(&root)).expect_err("a folder cannot be compared");
    assert_eq!(error.kind, ErrorKind::NotAFile);

    let _ = fs::remove_dir_all(&root);
}
