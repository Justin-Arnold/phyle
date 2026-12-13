use std::fs;
use std::os::unix::fs::MetadataExt;
use std::time::UNIX_EPOCH;

use super::{before, transfer};
use crate::backend::scratch::Scratch;
use crate::paths;
use crate::transfer::affected::{self, Shape, Snapshot};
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

#[test]
fn same_device_follows_a_destination_folder_that_is_a_link_but_not_a_source_link() {
    let root = Scratch::new("same-device-links");
    let file = root.join("notes.txt");
    fs::write(&file, "x").expect("write file");
    let here = root.join("here");
    fs::create_dir_all(&here).expect("make folder");
    // /proc is a filesystem of its own on Linux, never the scratch folder's.
    let elsewhere = root.join("elsewhere");
    std::os::unix::fs::symlink("/proc", &elsewhere).expect("link to /proc");
    let to_here = root.join("to-here");
    std::os::unix::fs::symlink(&here, &to_here).expect("link to here");
    let same = |paths: Vec<String>, into: &std::path::Path| {
        tauri::async_runtime::block_on(crate::transfer::same_device(
            &crate::remote::Remotes::default(),
            paths,
            Scratch::text(into),
        ))
        .expect("compare devices")
    };

    assert!(same(vec![Scratch::text(&file)], &here));
    assert!(same(vec![Scratch::text(&file)], &to_here));
    assert!(
        !same(vec![Scratch::text(&file)], &elsewhere),
        "the folder the link leads to is elsewhere"
    );
    // A link moves as itself, so its own device counts, not /proc's.
    assert!(same(vec![Scratch::text(&elsewhere)], &here));
}
