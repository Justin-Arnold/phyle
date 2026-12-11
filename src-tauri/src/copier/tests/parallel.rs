use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::{assert_good_files_copied, item, plain, tree_with_a_broken_link};
use crate::backend::scratch::Scratch;
use crate::copier::{copy_parallel, Symlinks};
use crate::error::{Error, ErrorKind};

#[test]
fn a_parallel_copy_reproduces_a_nested_tree_exactly() {
    let root = Scratch::new("parallel-tree");
    let src = root.join("src");
    let dst = root.join("dst");
    fs::create_dir_all(src.join("sub/deeper")).expect("nested src");

    // Enough files for the workers to overlap, each with its own content so
    // a mix-up would show.
    for index in 0..120 {
        let payload = format!("file-{index}-").repeat(64);
        fs::write(src.join(format!("f{index}.bin")), &payload).expect("write file");
    }
    for index in 0..40 {
        fs::write(
            src.join("sub").join(format!("g{index}.bin")),
            format!("g{index}"),
        )
        .expect("write sub file");
    }
    fs::write(src.join("sub/deeper/leaf.txt"), "leaf").expect("write leaf");
    fs::set_permissions(src.join("f0.bin"), fs::Permissions::from_mode(0o640)).expect("chmod");

    copy_parallel(&[plain(&src, &dst)], 8, |_progress| {}, |_path| Ok(())).expect("parallel copy");

    for index in 0..120 {
        let payload = format!("file-{index}-").repeat(64);
        assert_eq!(
            fs::read(dst.join(format!("f{index}.bin"))).expect("read copied file"),
            payload.into_bytes(),
            "f{index} content mismatch"
        );
    }
    for index in 0..40 {
        assert_eq!(
            fs::read_to_string(dst.join("sub").join(format!("g{index}.bin")))
                .expect("read sub file"),
            format!("g{index}")
        );
    }
    assert_eq!(
        fs::read_to_string(dst.join("sub/deeper/leaf.txt")).expect("read leaf"),
        "leaf"
    );
    // Each file keeps its permissions here too.
    assert_eq!(
        fs::metadata(dst.join("f0.bin"))
            .expect("dst meta")
            .permissions()
            .mode()
            & 0o777,
        0o640
    );
}

#[test]
fn a_parallel_copy_carries_on_past_a_failed_item() {
    let root = Scratch::new("parallel-continue");
    let src = root.join("src");
    let good_dst = root.join("good");
    fs::create_dir_all(&src).expect("src");
    for index in 0..10 {
        fs::write(src.join(format!("f{index}.txt")), format!("c{index}")).expect("write");
    }

    let result = copy_parallel(
        &[
            // A missing source fails only its own item.
            plain(&root.join("does-not-exist"), &root.join("missing-dst")),
            plain(&src, &good_dst),
        ],
        4,
        |_progress| {},
        |_path| Ok(()),
    );

    assert!(result.is_err());
    for index in 0..10 {
        assert_eq!(
            fs::read_to_string(good_dst.join(format!("f{index}.txt"))).expect("good copy"),
            format!("c{index}")
        );
    }
}

#[test]
fn a_parallel_copy_stops_on_a_cancel_and_keeps_the_path_it_stopped_at() {
    let root = Scratch::new("parallel-cancel");
    let src = root.join("src");
    let dst = root.join("dst");
    fs::create_dir_all(&src).expect("src");
    for index in 0..40 {
        fs::write(src.join(format!("f{index}.txt")), "data").expect("write");
    }

    let calls = AtomicUsize::new(0);
    let result = copy_parallel(
        &[plain(&src, &dst)],
        4,
        |_progress| {},
        |path| {
            if calls.fetch_add(1, Ordering::Relaxed) > 2 {
                Err(Error::new(ErrorKind::Cancelled, "cancelled")
                    .with_path(path.map(|path| path.to_string_lossy().into_owned())))
            } else {
                Ok(())
            }
        },
    );

    let error = result.expect_err("cancelled copy should error");
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(
        error
            .path
            .as_deref()
            .is_some_and(|path| path.contains("parallel-cancel")),
        "{error:?}"
    );
}

#[test]
fn one_bad_file_in_a_tree_leaves_the_rest_copied_in_parallel() {
    let root = Scratch::new("within-tree-par");
    let src = root.join("src");
    let dst = root.join("dst");
    tree_with_a_broken_link(&src);

    let result = copy_parallel(
        &[item(&src, &dst, false, Symlinks::Follow)],
        4,
        |_| {},
        |_| Ok(()),
    );

    assert!(result.is_err(), "the broken link should be reported");
    assert_good_files_copied(&dst);
}

/// Whether files on `path`'s filesystem can be copied by reflink, all at
/// once, so a copy reports no bytes partway.
fn shares_blocks(path: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    const BTRFS: i64 = 0x9123_683E;
    const XFS: i64 = 0x5846_5342;

    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).expect("path without NUL");
    // SAFETY: `path` is NUL-terminated and `stats` is written by the call.
    let mut stats: libc::statfs = unsafe { std::mem::zeroed() };
    let found = unsafe { libc::statfs(path.as_ptr(), &mut stats) } == 0;
    #[allow(clippy::useless_conversion)]
    let kind = i64::from(stats.f_type);
    found && (kind == BTRFS || kind == XFS)
}

#[test]
fn a_parallel_copy_reports_bytes_partway_through_a_big_file() {
    let root = Scratch::new("parallel-partway");
    if shares_blocks(&root) {
        return;
    }
    let src = root.join("src");
    let dst = root.join("dst");
    fs::create_dir(&src).expect("make source");
    let size = 40 * 1024 * 1024;
    fs::write(src.join("big.bin"), vec![7_u8; size]).expect("write big file");
    fs::write(src.join("small.txt"), b"small").expect("write small file");
    let reports = std::sync::Mutex::new(Vec::new());

    copy_parallel(
        &[plain(&src, &dst)],
        2,
        |progress| reports.lock().expect("reports").push(progress),
        |_path| Ok(()),
    )
    .expect("parallel copy");

    let reports = reports.into_inner().expect("reports");
    let total = reports.last().expect("a last report").total_bytes;
    assert_eq!(total, size as u64 + 5);
    assert!(
        reports
            .iter()
            .any(|progress| progress.processed_bytes > 5 && progress.processed_bytes < size as u64),
        "a report lands inside the big file: {:?}",
        reports
            .iter()
            .map(|progress| progress.processed_bytes)
            .collect::<Vec<_>>()
    );
    assert!(
        reports
            .iter()
            .any(|progress| progress.current_total_bytes == size as u64
                && progress.current_bytes > 0
                && progress.current_bytes < size as u64),
        "a report says how far into the big file the copy is"
    );
    assert_eq!(
        fs::read(dst.join("big.bin")).expect("read copy").len(),
        size
    );
}
