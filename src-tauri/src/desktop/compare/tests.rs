//! Tests for comparing folders, on real trees in a temporary folder.

use super::*;
use crate::paths;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

fn set_mtime(path: &Path, secs: u64) {
    let file = fs::File::options()
        .write(true)
        .open(path)
        .expect("open for mtime");
    file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .expect("set mtime");
}

fn status_of<'a>(result: &'a Comparison, rel: &str) -> Option<&'a str> {
    result
        .entries
        .iter()
        .find(|entry| entry.relative_path == rel)
        .map(|entry| entry.status.as_str())
}

#[test]
fn classifies_directory_differences() {
    let (root, left, right) = compare_root("differences");

    // Identical: same content, same mtime.
    fs::write(left.join("same.txt"), "hello").unwrap();
    fs::write(right.join("same.txt"), "hello").unwrap();
    set_mtime(&left.join("same.txt"), 1_000_000);
    set_mtime(&right.join("same.txt"), 1_000_000);

    // Present on only one side.
    fs::write(left.join("left-only.txt"), "L").unwrap();
    fs::write(right.join("right-only.txt"), "R").unwrap();

    // Differs by size (same mtime).
    fs::write(left.join("diff.txt"), "aaaa").unwrap();
    fs::write(right.join("diff.txt"), "bb").unwrap();
    set_mtime(&left.join("diff.txt"), 1_000_000);
    set_mtime(&right.join("diff.txt"), 1_000_000);

    // Same size, left modified later → left_newer.
    fs::write(left.join("newer.txt"), "xy").unwrap();
    fs::write(right.join("newer.txt"), "xy").unwrap();
    set_mtime(&left.join("newer.txt"), 1_000_500);
    set_mtime(&right.join("newer.txt"), 1_000_000);

    // Common directory containing a left-only nested file.
    fs::create_dir_all(left.join("sub")).unwrap();
    fs::create_dir_all(right.join("sub")).unwrap();
    fs::write(left.join("sub/nested.txt"), "n").unwrap();

    let result = compare_paths(&left, &right, &Options::default());

    assert_eq!(status_of(&result, "left-only.txt"), Some("only_left"));
    assert_eq!(status_of(&result, "right-only.txt"), Some("only_right"));
    assert_eq!(status_of(&result, "diff.txt"), Some("differs"));
    assert_eq!(status_of(&result, "newer.txt"), Some("left_newer"));
    // Nested file under a common directory is reported with its relative path.
    assert_eq!(status_of(&result, "sub/nested.txt"), Some("only_left"));
    // Identical file is counted, never listed.
    assert_eq!(status_of(&result, "same.txt"), None);

    assert_eq!(result.only_left, 2); // left-only.txt + sub/nested.txt
    assert_eq!(result.only_right, 1);
    assert_eq!(result.differing, 2); // diff.txt + newer.txt
    assert_eq!(result.identical, 1); // same.txt
    assert!(!result.truncated);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn hidden_files_excluded_by_default() {
    let (root, left, right) = compare_root("hidden");
    fs::write(left.join(".secret"), "x").unwrap();

    let hidden_off = compare_paths(&left, &right, &Options::default());
    assert_eq!(hidden_off.entries.len(), 0);

    let hidden_on = compare_paths(
        &left,
        &right,
        &Options {
            include_hidden: true,
            max_depth: 64,
            compare_contents: false,
        },
    );
    assert_eq!(status_of(&hidden_on, ".secret"), Some("only_left"));

    let _ = fs::remove_dir_all(&root);
}

fn compare_root(label: &str) -> (PathBuf, PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("phyle-compare-{label}-{}", paths::nonce(10)));
    let left = root.join("left");
    let right = root.join("right");
    fs::create_dir_all(&left).expect("create left");
    fs::create_dir_all(&right).expect("create right");
    (root, left, right)
}

fn write_with_mtime(path: &Path, contents: &str, secs: u64) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent");
    }
    fs::write(path, contents).expect("write file");
    set_mtime(path, secs);
}

fn compare_paths(left: &Path, right: &Path, options: &Options) -> Comparison {
    compare(left.to_str().unwrap(), right.to_str().unwrap(), options).expect("compare folders")
}

type EntrySummary = (
    String,
    String,
    String,
    bool,
    Option<(Option<u64>, bool)>,
    Option<(Option<u64>, bool)>,
);

fn entry_summaries(result: &Comparison) -> Vec<EntrySummary> {
    result
        .entries
        .iter()
        .map(|entry| {
            (
                entry.relative_path.clone(),
                entry.name.clone(),
                entry.status.as_str().to_string(),
                entry.is_dir,
                entry.left.as_ref().map(|side| (side.size, side.is_dir)),
                entry.right.as_ref().map(|side| (side.size, side.is_dir)),
            )
        })
        .collect()
}

fn summary(
    relative_path: &str,
    status: &str,
    is_dir: bool,
    left: Option<(Option<u64>, bool)>,
    right: Option<(Option<u64>, bool)>,
) -> EntrySummary {
    (
        relative_path.to_string(),
        relative_path.rsplit('/').next().unwrap().to_string(),
        status.to_string(),
        is_dir,
        left,
        right,
    )
}

/// Lays out every pairing the comparison distinguishes.
fn write_classification_tree(left: &Path, right: &Path) {
    const T: u64 = 1_000_000;

    write_with_mtime(&left.join("same.txt"), "hello", T);
    write_with_mtime(&right.join("same.txt"), "hello", T);
    write_with_mtime(&left.join("near.txt"), "hello", T);
    write_with_mtime(&right.join("near.txt"), "hello", T + 2);
    write_with_mtime(&left.join("size.txt"), "aaaa", T);
    write_with_mtime(&right.join("size.txt"), "bb", T);
    write_with_mtime(&left.join("content.txt"), "abcd", T);
    write_with_mtime(&right.join("content.txt"), "wxyz", T);
    write_with_mtime(&left.join("left-newer.txt"), "x", T + 3);
    write_with_mtime(&right.join("left-newer.txt"), "y", T);
    write_with_mtime(&left.join("right-newer.txt"), "x", T);
    write_with_mtime(&right.join("right-newer.txt"), "y", T + 10);
    write_with_mtime(&left.join("size-and-newer.txt"), "long content", T + 100);
    write_with_mtime(&right.join("size-and-newer.txt"), "s", T);
    write_with_mtime(&left.join("only-left.txt"), "L", T);
    write_with_mtime(&right.join("only-right.txt"), "R", T);
    write_with_mtime(&left.join("only-left-dir").join("child.txt"), "c", T);
    write_with_mtime(&left.join("kind.txt"), "file", T);
    fs::create_dir_all(right.join("kind.txt")).expect("folder named like a file");
    fs::create_dir_all(left.join("kind-dir")).expect("folder");
    write_with_mtime(&right.join("kind-dir"), "file", T);
    write_with_mtime(&left.join("nested").join("same.txt"), "n", T);
    write_with_mtime(&right.join("nested").join("same.txt"), "n", T);
    write_with_mtime(&right.join("nested").join("only-right.txt"), "r", T);
    write_with_mtime(
        &left.join("nested").join("deeper").join("leaf.txt"),
        "leaf",
        T,
    );
    write_with_mtime(
        &right.join("nested").join("deeper").join("leaf.txt"),
        "leaf, longer",
        T,
    );
    std::os::unix::fs::symlink("nested", left.join("dir-link")).expect("folder symlink");
    fs::create_dir_all(right.join("dir-link")).expect("real folder");
}

#[test]
fn compare_classifies_every_pairing_of_files_and_folders() {
    let (root, left, right) = compare_root("classification");
    write_classification_tree(&left, &right);

    let result = compare_paths(&left, &right, &Options::default());

    let file = |size: u64| Some((Some(size), false));
    let folder = Some((None, true));
    assert_eq!(
        entry_summaries(&result),
        vec![
            summary("dir-link", "type_conflict", false, file(6), folder),
            summary("kind-dir", "type_conflict", true, folder, file(4)),
            summary("kind.txt", "type_conflict", false, file(4), folder),
            summary("left-newer.txt", "left_newer", false, file(1), file(1)),
            summary(
                "nested/deeper/leaf.txt",
                "differs",
                false,
                file(4),
                file(12)
            ),
            summary("nested/only-right.txt", "only_right", false, None, file(1)),
            summary("only-left-dir", "only_left", true, folder, None),
            summary("only-left.txt", "only_left", false, file(1), None),
            summary("only-right.txt", "only_right", false, None, file(1)),
            summary("right-newer.txt", "right_newer", false, file(1), file(1)),
            summary("size-and-newer.txt", "left_newer", false, file(12), file(1)),
            summary("size.txt", "differs", false, file(4), file(2)),
        ]
    );
    assert_eq!(result.only_left, 2);
    assert_eq!(result.only_right, 2);
    assert_eq!(result.differing, 8);
    assert_eq!(
        result.identical, 4,
        "same.txt, near.txt, content.txt (same size and time) and nested/same.txt"
    );
    assert!(!result.truncated);
    assert_eq!(result.left_root, left.to_string_lossy());
    assert_eq!(result.right_root, right.to_string_lossy());

    let size_entry = result
        .entries
        .iter()
        .find(|entry| entry.relative_path == "size.txt")
        .expect("size entry");
    assert_eq!(
        size_entry.left.as_ref().and_then(|side| side.modified_at),
        Some(1_000_000)
    );
    assert_eq!(
        size_entry.right.as_ref().and_then(|side| side.modified_at),
        Some(1_000_000)
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn compare_result_serializes_with_camel_case_keys() {
    let (root, left, right) = compare_root("serialize");
    write_with_mtime(&left.join("a.txt"), "abc", 7);

    let value = serde_json::to_value(compare_paths(&left, &right, &Options::default()))
        .expect("serialize compare result");

    assert_eq!(
        value,
        serde_json::json!({
            "leftRoot": left.to_string_lossy(),
            "rightRoot": right.to_string_lossy(),
            "entries": [{
                "relativePath": "a.txt",
                "name": "a.txt",
                "isDir": false,
                "left": { "size": 3, "modifiedAt": 7, "isDir": false },
                "right": null,
                "status": "only_left",
            }],
            "onlyLeft": 1,
            "onlyRight": 0,
            "differing": 0,
            "identical": 0,
            "truncated": false,
        })
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn compare_stops_descending_past_max_depth() {
    let (root, left, right) = compare_root("depth");
    write_with_mtime(&left.join("top.txt"), "left", 10);
    write_with_mtime(&left.join("a").join("one.txt"), "1", 10);
    write_with_mtime(&left.join("a").join("b").join("two.txt"), "2", 10);
    fs::create_dir_all(right.join("a").join("b")).expect("right folders");

    let relative_paths = |max_depth: usize| {
        let result = compare_paths(
            &left,
            &right,
            &Options {
                include_hidden: false,
                max_depth,
                compare_contents: false,
            },
        );
        (
            result
                .entries
                .iter()
                .map(|entry| entry.relative_path.clone())
                .collect::<Vec<_>>(),
            result.only_left,
        )
    };

    assert_eq!(relative_paths(0), (vec!["top.txt".to_string()], 1));
    assert_eq!(
        relative_paths(1),
        (vec!["a/one.txt".to_string(), "top.txt".to_string()], 2)
    );
    assert_eq!(
        relative_paths(2),
        (
            vec![
                "a/b/two.txt".to_string(),
                "a/one.txt".to_string(),
                "top.txt".to_string()
            ],
            3
        )
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn compare_rejects_files_missing_paths_and_non_local_paths_but_follows_a_linked_root() {
    let (root, left, right) = compare_root("errors");
    fs::write(root.join("file.txt"), "file").expect("file");
    std::os::unix::fs::symlink(&left, root.join("left-link")).expect("folder symlink");
    let run = |left: &str, right: &str| {
        compare(left, right, &Options::default()).expect_err("comparison should fail")
    };
    let right_str = right.to_string_lossy().into_owned();

    let file_error = run(&root.join("file.txt").to_string_lossy(), &right_str);
    assert_eq!(file_error.kind, ErrorKind::NotAFolder);
    assert_eq!(
        file_error.message,
        "Folder comparison requires a folder on each side."
    );

    fs::write(left.join("same.txt"), "x").expect("left file");
    fs::write(right.join("other.txt"), "x").expect("right file");
    let linked = compare_paths(&root.join("left-link"), &right, &Options::default());
    assert_eq!((linked.only_left, linked.only_right), (1, 1));

    let missing_error = run(&root.join("missing").to_string_lossy(), &right_str);
    assert_eq!(missing_error.kind, ErrorKind::Io);
    assert!(missing_error
        .message
        .starts_with("Unable to read folder for comparison: "));

    for (left_path, right_path) in [
        ("archive:///tmp/a.zip!/", right_str.as_str()),
        (right_str.as_str(), "archive:///tmp/a.zip!/folder"),
        ("remote://server/folder", right_str.as_str()),
        (right_str.as_str(), "remote://server"),
    ] {
        let error = run(left_path, right_path);
        assert_eq!(
            error.kind,
            ErrorKind::Unsupported,
            "{left_path} {right_path}"
        );
        assert_eq!(
            error.message,
            "Folder comparison is available for local folders only."
        );
        assert_eq!(error.path, None);
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn compare_contents_reads_files_that_look_the_same() {
    let (root, left, right) = compare_root("contents");
    for (name, left_text, right_text) in [
        ("same.txt", "abcd", "abcd"),
        ("swapped.txt", "abcd", "abdc"),
    ] {
        write_with_mtime(&left.join(name), left_text, 1_700_000_000);
        write_with_mtime(&right.join(name), right_text, 1_700_000_000);
    }
    let big = vec![7_u8; 200 * 1024];
    let mut changed = big.clone();
    changed[150 * 1024] = 8;
    fs::write(left.join("big.bin"), &big).unwrap();
    fs::write(right.join("big.bin"), &changed).unwrap();
    fs::write(left.join("big-same.bin"), &big).unwrap();
    fs::write(right.join("big-same.bin"), &big).unwrap();
    for name in ["big.bin", "big-same.bin"] {
        set_mtime(&left.join(name), 1_700_000_000);
        set_mtime(&right.join(name), 1_700_000_000);
    }
    // Links of the same length, made in the same moment, to different places.
    std::os::unix::fs::symlink("a.txt", left.join("link")).unwrap();
    std::os::unix::fs::symlink("b.txt", right.join("link")).unwrap();

    let by_metadata = compare_paths(&left, &right, &Options::default());
    assert_eq!(
        by_metadata.differing, 0,
        "same sizes and times look the same"
    );

    let options = Options {
        compare_contents: true,
        ..Options::default()
    };
    let by_contents = compare_paths(&left, &right, &options);
    let differs = by_contents
        .entries
        .iter()
        .map(|entry| (entry.relative_path.as_str(), entry.status))
        .collect::<Vec<_>>();
    assert_eq!(
        differs,
        [
            ("big.bin", Status::Differs),
            ("link", Status::Differs),
            ("swapped.txt", Status::Differs)
        ]
    );
    assert_eq!(by_contents.identical, 2);

    let _ = fs::remove_dir_all(&root);
}
