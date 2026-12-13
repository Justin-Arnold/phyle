//! Tests for measuring sizes, on real trees in a temporary folder.

use super::*;
use crate::jobs::Jobs;
use std::time::{SystemTime, UNIX_EPOCH};

fn test_root(name: &str) -> PathBuf {
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("phyle-size-{name}-{}-{nonce}", std::process::id()));

    fs::create_dir_all(&root).expect("create test root");
    root
}

fn cleanup(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

fn measure(roots: Vec<PathBuf>) -> Sizes {
    walk(
        &JobCtx::detached(Jobs::default(), None),
        roots,
        |_, _| {},
        |_, _| {},
    )
    .expect("measure")
}

fn disk_bytes(paths: &[&Path]) -> u64 {
    paths
        .iter()
        .map(|path| on_disk(&fs::symlink_metadata(path).expect("item metadata")))
        .sum()
}

#[test]
fn a_nested_tree_counts_every_file_folder_and_link_once() {
    let root = test_root("nested");
    let sub = root.join("sub");
    let deeper = sub.join("deeper");
    let empty = sub.join("empty");
    fs::create_dir_all(&deeper).expect("create deeper");
    fs::create_dir_all(&empty).expect("create empty");
    fs::write(root.join("a.txt"), vec![b'a'; 10]).expect("write a");
    fs::write(sub.join("b.txt"), vec![b'b'; 20]).expect("write b");
    fs::write(deeper.join("c.txt"), vec![b'c'; 30]).expect("write c");
    std::os::unix::fs::symlink("a.txt", root.join("file-link")).expect("file link");
    std::os::unix::fs::symlink("sub", root.join("folder-link")).expect("folder link");

    let result = measure(vec![root.clone()]);

    assert_eq!(result.files, 3);
    assert_eq!(result.directories, 4);
    assert_eq!(result.symlinks, 2);
    assert_eq!(result.skipped, 0);
    assert_eq!(
        result.logical_bytes,
        10 + 20 + 30 + "a.txt".len() as u64 + "sub".len() as u64,
        "links add the length of their own target text"
    );
    assert_eq!(
        result.disk_bytes,
        disk_bytes(&[
            &root,
            &sub,
            &deeper,
            &empty,
            &root.join("a.txt"),
            &sub.join("b.txt"),
            &deeper.join("c.txt"),
            &root.join("file-link"),
            &root.join("folder-link"),
        ])
    );

    cleanup(&root);
}

#[test]
fn symlinks_are_counted_as_links_and_never_followed() {
    let root = test_root("symlinks");
    let outside = root.join("outside");
    let inside = root.join("inside");
    fs::create_dir_all(&outside).expect("create outside");
    fs::create_dir_all(&inside).expect("create inside");
    fs::write(outside.join("big.bin"), vec![0_u8; 5000]).expect("write big");
    let target = outside.to_string_lossy().into_owned();
    std::os::unix::fs::symlink(&outside, inside.join("to-outside")).expect("folder link");
    std::os::unix::fs::symlink(root.join("missing"), inside.join("dangling"))
        .expect("dangling link");

    let tree = measure(vec![inside.clone()]);
    assert_eq!(tree.files, 0);
    assert_eq!(tree.directories, 1);
    assert_eq!(tree.symlinks, 2);
    assert_eq!(
        tree.logical_bytes,
        target.len() as u64 + root.join("missing").to_string_lossy().len() as u64
    );

    let link_root = measure(vec![inside.join("to-outside")]);
    assert_eq!(
        link_root.symlinks, 1,
        "a selected link is not followed either"
    );
    assert_eq!(link_root.files, 0);
    assert_eq!(link_root.directories, 0);
    assert_eq!(link_root.logical_bytes, target.len() as u64);

    cleanup(&root);
}

#[test]
fn hard_links_count_as_files_each_but_their_bytes_once() {
    let root = test_root("hard-links");
    let first = root.join("first.bin");
    let second = root.join("second.bin");
    fs::write(&first, vec![1_u8; 1000]).expect("write first");
    fs::hard_link(&first, &second).expect("hard link");
    fs::write(root.join("single.bin"), vec![2_u8; 10]).expect("write single");

    let result = measure(vec![root.clone()]);

    assert_eq!(result.files, 3);
    assert_eq!(result.logical_bytes, 1010);
    assert_eq!(
        result.disk_bytes,
        disk_bytes(&[&root, &first, &root.join("single.bin")])
    );

    cleanup(&root);
}

#[test]
fn a_folder_given_twice_is_counted_once() {
    let root = test_root("folder-twice");
    let folder = root.join("folder");
    fs::create_dir_all(&folder).expect("create folder");
    fs::write(folder.join("a.txt"), vec![0_u8; 7]).expect("write file");

    let result = measure(vec![folder.clone(), folder.clone()]);

    assert_eq!(result.directories, 1);
    assert_eq!(result.files, 1);
    assert_eq!(result.logical_bytes, 7);

    cleanup(&root);
}

#[test]
fn a_file_given_twice_or_inside_a_given_folder_is_counted_once() {
    let root = test_root("file-twice");
    let folder = root.join("folder");
    let file = folder.join("a.txt");
    fs::create_dir_all(&folder).expect("create folder");
    fs::write(&file, vec![0_u8; 7]).expect("write file");

    let twice = measure(vec![file.clone(), file.clone()]);
    assert_eq!(twice.files, 1);
    assert_eq!(twice.logical_bytes, 7);

    for roots in [
        vec![folder.clone(), file.clone()],
        vec![file.clone(), folder.clone()],
    ] {
        let nested = measure(roots);
        assert_eq!(nested.directories, 1);
        assert_eq!(nested.files, 1);
        assert_eq!(nested.logical_bytes, 7);
    }

    // A sibling whose name only starts the same is its own root.
    let beside = root.join("folder2");
    fs::write(&beside, vec![0_u8; 3]).expect("write sibling");
    let both = measure(vec![folder.clone(), beside]);
    assert_eq!(both.files, 2);
    assert_eq!(both.logical_bytes, 10);

    cleanup(&root);
}

#[test]
fn a_missing_path_is_skipped_not_an_error() {
    let root = test_root("missing");
    fs::write(root.join("real.txt"), vec![0_u8; 3]).expect("write file");

    let result = measure(vec![root.join("missing"), root.join("real.txt")]);

    assert_eq!(result.skipped, 1);
    assert_eq!(result.files, 1);
    assert_eq!(result.logical_bytes, 3);

    cleanup(&root);
}

#[test]
fn an_unreadable_folder_is_counted_and_also_skipped() {
    use std::os::unix::fs::PermissionsExt;

    let root = test_root("unreadable");
    let locked = root.join("locked");
    fs::create_dir_all(&locked).expect("create locked");
    fs::write(locked.join("hidden.txt"), vec![0_u8; 50]).expect("write file");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).expect("lock folder");

    let result = measure(vec![root.clone()]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("unlock folder");
    cleanup(&root);

    // root can read any folder, so the skip only shows for a normal user.
    if unsafe { libc::geteuid() } != 0 {
        assert_eq!(result.directories, 2);
        assert_eq!(result.skipped, 1);
        assert_eq!(result.files, 0);
        assert_eq!(result.logical_bytes, 0);
    }
}

#[test]
fn a_fifo_counts_as_a_file() {
    let root = test_root("fifo");
    let fifo = root.join("pipe");
    let c_path = std::ffi::CString::new(fifo.to_string_lossy().into_owned()).expect("c path");
    assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o644) }, 0);

    let result = measure(vec![fifo.clone()]);

    assert_eq!(result.files, 1);
    assert_eq!(result.directories, 0);
    assert_eq!(result.symlinks, 0);
    assert_eq!(result.logical_bytes, 0);

    cleanup(&root);
}

#[test]
fn no_paths_measure_to_zero() {
    let result = measure(Vec::new());

    assert_eq!(result.logical_bytes, 0);
    assert_eq!(result.disk_bytes, 0);
    assert_eq!(result.files, 0);
    assert_eq!(result.directories, 0);
    assert_eq!(result.symlinks, 0);
    assert_eq!(result.skipped, 0);
}

#[test]
fn a_cancelled_job_stops_measuring_at_the_first_path() {
    let root = test_root("cancelled");
    let jobs = Jobs::default();
    jobs.cancel("job-1");

    let error = walk(
        &JobCtx::detached(jobs, Some("job-1".to_string())),
        vec![root.clone()],
        |_, _| {},
        |_, _| {},
    )
    .expect_err("cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.path, Some(root.to_string_lossy().into_owned()));

    cleanup(&root);
}

#[test]
fn progress_is_reported_at_the_start_after_each_entry_and_at_the_end() {
    let root = test_root("progress");
    fs::create_dir_all(root.join("sub")).expect("create sub");
    fs::write(root.join("sub/a.txt"), vec![0_u8; 4]).expect("write a");
    fs::write(root.join("b.txt"), vec![0_u8; 6]).expect("write b");
    let missing = PathBuf::from(format!("{}-missing", root.display()));
    let mut reports = Vec::new();
    let mut entry_reports = Vec::new();

    walk(
        &JobCtx::detached(Jobs::default(), None),
        // A missing root beside the first still counts as an entry.
        vec![
            root.clone(),
            PathBuf::from(format!("{}-missing", root.display())),
        ],
        |tally, at| {
            reports.push((
                tally.entries,
                tally.sizes.logical_bytes,
                at.map(Path::to_path_buf),
            ))
        },
        |tally, at| entry_reports.push((tally.entries, at.to_path_buf())),
    )
    .expect("measure");

    assert_eq!(reports, vec![(0, 0, None), (5, 10, None)]);
    assert_eq!(
        entry_reports
            .iter()
            .map(|(entries, _)| *entries)
            .collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5]
    );
    assert_eq!(entry_reports[0].1, root);
    assert_eq!(entry_reports[4].1, missing);

    cleanup(&root);
}

#[test]
fn a_regular_file_is_counted_unless_another_link_to_it_was_seen() {
    let root = test_root("count-rules");
    let single = root.join("single");
    let linked = root.join("linked");
    fs::write(&single, "x").expect("write single");
    fs::write(&linked, "x").expect("write linked");
    fs::hard_link(&linked, root.join("other")).expect("hard link");
    let single_metadata = fs::metadata(&single).expect("single metadata");
    let linked_metadata = fs::metadata(&linked).expect("linked metadata");
    let mut seen = Seen::default();

    assert!(seen.new_file(&single_metadata));
    assert!(seen.new_file(&single_metadata));
    assert!(
        seen.linked_files.is_empty(),
        "single links are not remembered"
    );
    assert!(seen.new_file(&linked_metadata));
    assert!(!seen.new_file(&linked_metadata));

    let folder_metadata = fs::metadata(&root).expect("folder metadata");
    assert!(seen.new_folder(&folder_metadata));
    assert!(!seen.new_folder(&folder_metadata));

    assert_eq!(on_disk(&single_metadata), single_metadata.blocks() * 512);

    cleanup(&root);
}

#[test]
fn merged_size_results_add_every_count_and_saturate() {
    let left = Sizes {
        logical_bytes: u64::MAX,
        disk_bytes: 1,
        files: 2,
        directories: 3,
        symlinks: 4,
        skipped: 5,
    };
    let right = Sizes {
        logical_bytes: 1,
        disk_bytes: 10,
        files: 20,
        directories: 30,
        symlinks: 40,
        skipped: 50,
    };

    let merged = left.plus(right);

    assert_eq!(merged.logical_bytes, u64::MAX);
    assert_eq!(merged.disk_bytes, 11);
    assert_eq!(merged.files, 22);
    assert_eq!(merged.directories, 33);
    assert_eq!(merged.symlinks, 44);
    assert_eq!(merged.skipped, 55);
}

#[test]
fn a_remote_size_converts_field_for_field_and_drops_its_entry_count() {
    let result = Sizes::from(Measured {
        logical_bytes: 1,
        disk_bytes: 2,
        files: 3,
        directories: 4,
        symlinks: 5,
        skipped: 6,
        processed_entries: 7,
    });

    assert_eq!(result.logical_bytes, 1);
    assert_eq!(result.disk_bytes, 2);
    assert_eq!(result.files, 3);
    assert_eq!(result.directories, 4);
    assert_eq!(result.symlinks, 5);
    assert_eq!(result.skipped, 6);
}

#[test]
fn a_size_result_serializes_with_camel_case_counts() {
    let value = serde_json::to_value(Sizes {
        logical_bytes: 1,
        disk_bytes: 2,
        files: 3,
        directories: 4,
        symlinks: 5,
        skipped: 6,
    })
    .expect("serializes");

    assert_eq!(
        value,
        serde_json::json!({
            "logicalBytes": 1,
            "diskBytes": 2,
            "files": 3,
            "directories": 4,
            "symlinks": 5,
            "skipped": 6,
        })
    );
}

#[test]
fn remote_roots_inside_others_on_the_same_remote_are_dropped() {
    let at = |remote: &str, inner: &str| RemoteRef {
        remote: remote.to_string(),
        inner: inner.to_string(),
    };
    let inside = |inner: &RemoteRef, outer: &RemoteRef| {
        inner.remote == outer.remote && Path::new(&inner.inner).starts_with(&outer.inner)
    };

    let kept = outermost(
        vec![
            at("nas", "music/a.flac"),
            at("nas", "music"),
            at("nas", "musicals"),
            at("box", "music"),
            at("nas", "music"),
        ],
        inside,
    );
    assert_eq!(
        kept,
        vec![
            at("nas", "music"),
            at("nas", "musicals"),
            at("box", "music")
        ]
    );
    assert_eq!(
        outermost(vec![at("nas", "a"), at("nas", "")], inside),
        vec![at("nas", "")],
        "the remote's top holds everything on it"
    );
}
