use std::fs::{self, File};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use super::{
    assert_good_files_copied, cancelled_at, copy_plain, item, missing, plain,
    tree_with_a_broken_link,
};
use crate::backend::scratch::Scratch;
use crate::copier::{copy_all, copy_parallel, move_all, Symlinks};
use crate::error::ErrorKind;

#[test]
fn a_folder_is_never_copied_or_moved_inside_itself() {
    let root = Scratch::new("descendant-target");
    let source = root.join("source");
    fs::create_dir_all(&source).expect("create source");
    fs::write(source.join("file.txt"), "data").expect("write source file");

    let sequential_destination = source.join("nested/sequential");
    let sequential_error = copy_all(
        &[plain(&source, &sequential_destination)],
        |_| {},
        |_| Ok(()),
    )
    .expect_err("sequential copy into a descendant must fail");
    assert_eq!(sequential_error.kind, ErrorKind::InvalidPath);
    assert!(!sequential_destination.exists());

    let parallel_destination = source.join("nested/parallel");
    let parallel_error = copy_parallel(
        &[plain(&source, &parallel_destination)],
        4,
        |_| {},
        |_| Ok(()),
    )
    .expect_err("parallel copy into a descendant must fail");
    assert_eq!(parallel_error.kind, ErrorKind::InvalidPath);
    assert!(!parallel_destination.exists());

    let move_destination = source.join("nested/moved");
    let move_error = move_all(&[plain(&source, &move_destination)], |_| {}, |_| Ok(()))
        .expect_err("move into a descendant must fail");
    assert_eq!(move_error.kind, ErrorKind::InvalidPath);
    assert!(source.exists());
    assert!(!move_destination.exists());
}

#[test]
fn the_inside_itself_check_resolves_symlinked_destination_folders() {
    let root = Scratch::new("descendant-symlink-parent");
    let source = root.join("source");
    let inside = source.join("inside");
    let alias = root.join("inside-alias");
    fs::create_dir_all(&inside).expect("create source child");
    std::os::unix::fs::symlink(&inside, &alias).expect("create destination parent alias");
    let destination = alias.join("copy");

    let error = copy_all(&[plain(&source, &destination)], |_| {}, |_| Ok(()))
        .expect_err("symlinked descendant must fail");

    assert_eq!(error.kind, ErrorKind::InvalidPath);
    assert!(!destination.exists());
}

#[test]
fn a_copy_reports_batch_and_current_file_progress() {
    let root = Scratch::new("copy-progress");
    let source = root.join("source.txt");
    let destination = root.join("destination.txt");
    fs::write(&source, "hello world").expect("write source");
    let mut events = Vec::new();

    copy_all(
        &[plain(&source, &destination)],
        |progress| events.push(progress),
        |_| Ok(()),
    )
    .expect("copy with progress");

    assert_eq!(
        fs::read_to_string(&destination).expect("read destination"),
        "hello world"
    );
    assert!(events.iter().any(|event| event.total_bytes == 11));
    assert!(events.iter().any(|event| event.current_total_bytes == 11));
    let final_event = events.last().expect("final progress event");
    assert_eq!(final_event.processed_bytes, final_event.total_bytes);
    assert_eq!(final_event.processed_entries, final_event.total_entries);
}

#[test]
fn one_bad_file_in_a_tree_leaves_the_rest_copied() {
    let root = Scratch::new("within-tree-seq");
    let src = root.join("src");
    let dst = root.join("dst");
    tree_with_a_broken_link(&src);

    let result = copy_all(
        &[item(&src, &dst, false, Symlinks::Follow)],
        |_| {},
        |_| Ok(()),
    );

    // The bad file is reported, but its siblings, a nested one included,
    // still copy.
    assert!(result.is_err(), "the broken link should be reported");
    assert_good_files_copied(&dst);
}

#[test]
fn an_empty_file_copies() {
    let root = Scratch::new("copy-empty");
    let source = root.join("empty.bin");
    let destination = root.join("empty-copy.bin");
    fs::write(&source, b"").expect("write empty source");

    copy_plain(&source, &destination).expect("copy empty file");

    let metadata = fs::metadata(&destination).expect("destination metadata");
    assert!(metadata.is_file());
    assert_eq!(metadata.len(), 0);
}

#[test]
fn a_copy_keeps_permissions_and_modified_time() {
    let root = Scratch::new("copy-metadata");
    let source = root.join("source.txt");
    let destination = root.join("destination.txt");
    fs::write(&source, "metadata test").expect("write source");
    fs::set_permissions(&source, fs::Permissions::from_mode(0o640)).expect("chmod source");

    // A distinctive past time, so a kept time can't be mistaken for "now".
    let past = SystemTime::UNIX_EPOCH + Duration::from_secs(1_400_000_000);
    File::open(&source)
        .expect("open source")
        .set_times(fs::FileTimes::new().set_modified(past))
        .expect("set source mtime");

    let source_meta = fs::metadata(&source).expect("source metadata");
    copy_plain(&source, &destination).expect("copy file");
    let dest_meta = fs::metadata(&destination).expect("destination metadata");

    assert_eq!(dest_meta.permissions().mode() & 0o777, 0o640);
    assert_eq!(
        dest_meta.modified().expect("destination mtime"),
        source_meta.modified().expect("source mtime"),
    );
}

#[test]
fn several_failed_items_become_one_partial_failure_after_the_rest_copy() {
    let root = Scratch::new("copy-continue");
    let good_source = root.join("good.txt");
    let good_dest = root.join("good-copy.txt");
    fs::write(&good_source, "good").expect("write good source");

    // Two missing items around a healthy one: the healthy one still copies,
    // and both failures become one error.
    let error = copy_all(
        &[
            missing(&root, "missing-a.txt"),
            plain(&good_source, &good_dest),
            missing(&root, "missing-b.txt"),
        ],
        |_| {},
        |_| Ok(()),
    )
    .expect_err("failed items should be reported");

    assert_eq!(error.kind, ErrorKind::Partial);
    assert_eq!(
        fs::read_to_string(&good_dest).expect("healthy item should still copy"),
        "good"
    );
    assert!(!root.join("missing-a.txt-copy").exists());
}

#[test]
fn one_failed_item_is_reported_as_its_own_error() {
    let root = Scratch::new("copy-single-failure");
    let good_source = root.join("good.txt");
    let good_dest = root.join("good-copy.txt");
    fs::write(&good_source, "good").expect("write good source");

    // One failure keeps its own kind, which still drives a sudo retry; the
    // healthy item still copies.
    let error = copy_all(
        &[
            missing(&root, "missing.txt"),
            plain(&good_source, &good_dest),
        ],
        |_| {},
        |_| Ok(()),
    )
    .expect_err("the failed item should be reported");

    assert_ne!(error.kind, ErrorKind::Partial);
    assert_eq!(
        fs::read_to_string(&good_dest).expect("healthy item should still copy"),
        "good"
    );
}

#[test]
fn a_copy_stops_when_the_checkpoint_cancels() {
    let root = Scratch::new("copy-cancel");
    let source = root.join("source.txt");
    let destination = root.join("destination.txt");
    fs::write(&source, "hello world").expect("write source");
    let mut checkpoints = 0;

    let error = copy_all(
        &[plain(&source, &destination)],
        |_| {},
        |_| {
            checkpoints += 1;

            if checkpoints > 1 {
                Err(cancelled_at(&source))
            } else {
                Ok(())
            }
        },
    )
    .expect_err("copy should stop at checkpoint");

    assert_eq!(error.kind, ErrorKind::Cancelled);
}

#[test]
fn a_copy_keeps_a_symlink_as_a_link_by_default() {
    let root = Scratch::new("copy-symlink-preserve");
    let target = root.join("target.txt");
    let source = root.join("link.txt");
    let destination = root.join("copied-link.txt");
    fs::write(&target, "linked").expect("write target");
    std::os::unix::fs::symlink("target.txt", &source).expect("create symlink");

    copy_plain(&source, &destination).expect("copy symlink");

    assert!(fs::symlink_metadata(&destination)
        .expect("read copied link metadata")
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_link(&destination).expect("read copied link"),
        PathBuf::from("target.txt")
    );
}

#[test]
fn a_copy_can_follow_a_symlink_to_its_target() {
    let root = Scratch::new("copy-symlink-follow");
    let target = root.join("target.txt");
    let source = root.join("link.txt");
    let destination = root.join("copied-target.txt");
    fs::write(&target, "linked").expect("write target");
    std::os::unix::fs::symlink("target.txt", &source).expect("create symlink");

    copy_all(
        &[item(&source, &destination, false, Symlinks::Follow)],
        |_| {},
        |_| Ok(()),
    )
    .expect("copy symlink target");

    assert!(!fs::symlink_metadata(&destination)
        .expect("read copied target metadata")
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_to_string(&destination).expect("read copied target"),
        "linked"
    );
}

#[test]
fn a_move_can_follow_a_symlink_on_one_device() {
    let root = Scratch::new("move-symlink-follow");
    let target = root.join("target.txt");
    let source = root.join("link.txt");
    let destination = root.join("moved-target.txt");
    fs::write(&target, "linked").expect("write target");
    std::os::unix::fs::symlink("target.txt", &source).expect("create symlink");

    move_all(
        &[item(&source, &destination, false, Symlinks::Follow)],
        |_| {},
        |_| Ok(()),
    )
    .expect("move symlink target");

    assert!(!source.exists());
    assert!(target.exists());
    assert!(!fs::symlink_metadata(&destination)
        .expect("read moved target metadata")
        .file_type()
        .is_symlink());
    assert_eq!(
        fs::read_to_string(&destination).expect("read moved target"),
        "linked"
    );
}

#[test]
fn a_cancelled_followed_move_leaves_no_stage() {
    let root = Scratch::new("move-symlink-follow-cancel");
    let target = root.join("target.txt");
    let source = root.join("link.txt");
    let destination = root.join("moved-target.txt");
    fs::write(&target, "linked").expect("write target");
    std::os::unix::fs::symlink("target.txt", &source).expect("create symlink");
    let has_move_stage = || {
        fs::read_dir(&*root)
            .expect("read test root")
            .filter_map(Result::ok)
            .any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".phyle-move-")
            })
    };

    let error = move_all(
        &[item(&source, &destination, false, Symlinks::Follow)],
        |_| {},
        |_| {
            if has_move_stage() {
                Err(cancelled_at(&source))
            } else {
                Ok(())
            }
        },
    )
    .expect_err("move should stop when cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(fs::symlink_metadata(&source)
        .expect("source link should remain")
        .file_type()
        .is_symlink());
    assert!(!destination.exists());
    assert!(!has_move_stage());
}
