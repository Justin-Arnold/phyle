use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::UNIX_EPOCH;

use super::{before, transfer};
use crate::backend::scratch::Scratch;
use crate::model::Progress;
use crate::paths;
use crate::transfer::affected::{self, Shape, Snapshot};
use crate::transfer::local_runner::Combined;
use crate::transfer::Op;

#[test]
fn a_copy_error_affected_the_destination_only_if_its_snapshot_changed() {
    let root = Scratch::new("copy-affected");
    let source = root.join("source.txt");
    let destination = root.join("destination.txt");
    fs::write(&source, "source").expect("write source");
    let item = transfer(&Scratch::text(&source), &Scratch::text(&destination));
    let source_before = Snapshot::take(&item.from);

    let absent = Snapshot::take(&item.to);
    assert!(!before(&source_before, &absent).changed(Op::Copy, &item));

    fs::write(&destination, "partial").expect("write destination");
    assert!(before(&source_before, &absent).changed(Op::Copy, &item));

    let present = Snapshot::take(&item.to);
    assert!(!before(&source_before, &present).changed(Op::Copy, &item));

    fs::write(&destination, "partial plus more").expect("grow destination");
    assert!(before(&source_before, &present).changed(Op::Copy, &item));

    let grown = Snapshot::take(&item.to);
    fs::remove_file(&source).expect("remove source");
    assert!(
        !before(&source_before, &grown).changed(Op::Copy, &item),
        "a copy ignores changes to its source"
    );
}

#[test]
fn a_move_error_affected_items_if_either_side_changed() {
    let root = Scratch::new("move-affected");
    let source = root.join("source.txt");
    let destination = root.join("destination.txt");
    fs::write(&source, "source").expect("write source");
    let item = transfer(&Scratch::text(&source), &Scratch::text(&destination));
    let source_before = Snapshot::take(&item.from);
    let destination_before = Snapshot::take(&item.to);

    assert!(!before(&source_before, &destination_before).changed(Op::Move, &item));

    fs::remove_file(&source).expect("remove source");
    assert!(before(&source_before, &destination_before).changed(Op::Move, &item));

    let source_gone = Snapshot::take(&item.from);
    fs::write(&destination, "arrived").expect("write destination");
    assert!(before(&source_gone, &destination_before).changed(Op::Move, &item));
}

fn progress(processed: u64, total: u64, current: &str) -> Progress {
    Progress {
        processed_bytes: processed,
        total_bytes: total,
        processed_entries: processed / 10,
        total_entries: total / 10,
        current_path: Some(current.to_string()),
        current_bytes: processed,
        current_total_bytes: total,
    }
}

#[test]
fn copy_progress_sums_every_slot_and_takes_the_current_item_from_the_latest() {
    let combined = Combined::new(3);

    combined.update(0, progress(100, 200, "/a"));
    let summed = combined.update(2, progress(30, 50, "/c"));

    assert_eq!(summed.processed_bytes, 130);
    assert_eq!(summed.total_bytes, 250);
    assert_eq!(summed.processed_entries, 13);
    assert_eq!(summed.total_entries, 25);
    assert_eq!(summed.current_path.as_deref(), Some("/c"));
    assert_eq!(summed.current_bytes, 30);
    assert_eq!(summed.current_total_bytes, 50);

    let replaced = combined.update(0, progress(150, 200, "/a"));
    assert_eq!(
        replaced.processed_bytes, 180,
        "a slot is replaced, not added to"
    );
    assert_eq!(replaced.current_path.as_deref(), Some("/a"));
}

#[test]
fn a_local_snapshot_records_shape_size_time_and_identity() {
    let root = Scratch::new("snapshot");
    let folder = root.join("folder");
    let file = root.join("file.txt");
    let link = root.join("link");
    fs::create_dir_all(&folder).expect("create folder");
    fs::write(&file, "12345").expect("write file");
    std::os::unix::fs::symlink(&folder, &link).expect("create link");
    let metadata = fs::metadata(&file).expect("file metadata");

    let snapshot = Snapshot::take(&Scratch::text(&file)).expect("file snapshot");
    assert_eq!(snapshot.shape, Shape::Plain);
    assert_eq!(snapshot.len, 5);
    assert_eq!(snapshot.device, metadata.dev());
    assert_eq!(snapshot.inode, metadata.ino());
    assert_eq!(
        snapshot.mtime_ns,
        Some(
            metadata
                .modified()
                .expect("modified")
                .duration_since(UNIX_EPOCH)
                .expect("after epoch")
                .as_nanos()
        )
    );

    assert_eq!(
        Snapshot::take(&Scratch::text(&folder))
            .expect("folder")
            .shape,
        Shape::Folder
    );
    let link_snapshot = Snapshot::take(&Scratch::text(&link)).expect("link");
    assert_eq!(
        link_snapshot.shape,
        Shape::Link,
        "a link to a folder is still a link"
    );
    assert_eq!(link_snapshot.len, Scratch::text(&folder).len() as u64);
    assert_eq!(Snapshot::take(&Scratch::text(&root.join("missing"))), None);

    assert!(affected::is_folder(&Scratch::text(&folder)));
    assert!(!affected::is_folder(&Scratch::text(&link)));
    assert!(!affected::is_folder(&Scratch::text(&file)));
    assert!(affected::exists(&Scratch::text(&link)));
    assert!(!affected::exists(&Scratch::text(&root.join("missing"))));
}

#[test]
fn a_local_snapshot_changes_when_a_file_is_replaced_with_the_same_size() {
    let root = Scratch::new("snapshot-replace");
    let file = root.join("file.txt");
    let replacement = root.join("replacement.txt");
    fs::write(&file, "same").expect("write file");
    let before = Snapshot::take(&Scratch::text(&file));
    fs::write(&replacement, "same").expect("write replacement");
    fs::rename(&replacement, &file).expect("replace file");

    assert_ne!(Snapshot::take(&Scratch::text(&file)), before);
}

#[test]
fn a_local_snapshot_expands_the_home_folder() {
    let home = paths::home().expect("home folder");

    // The same folder. Its time isn't compared: other tests can write in it
    // between the two looks, where the home folder is the temp folder.
    let expanded = Snapshot::take(" ~ ").expect("the home folder");
    let direct = Snapshot::take(&Scratch::text(&home)).expect("the home folder");
    assert_eq!(
        (&expanded.shape, expanded.device, expanded.inode),
        (&direct.shape, direct.device, direct.inode)
    );
    assert!(Snapshot::take("~").is_some());
}
