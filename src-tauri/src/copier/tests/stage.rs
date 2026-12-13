use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use super::{cancelled_at, item, stages};
use crate::backend::local;
use crate::backend::scratch::Scratch;
use crate::copier::stage::{commit, crosses_devices, discard, place_moved_with, sibling};
use crate::copier::symlink::{copy_link, copy_link_with};
use crate::copier::walk::{make_folder, Walk};
use crate::copier::{copy_all, Symlinks};
use crate::error::{Error, ErrorKind};
use crate::model::Progress;

fn denied(what: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::PermissionDenied, what.to_string())
}

#[test]
fn a_new_folder_never_merges_into_one_that_appeared_first() {
    let root = Scratch::new("directory-no-clobber");
    let destination = root.join("destination");
    fs::create_dir(&destination).expect("create racing destination");
    fs::write(destination.join("external.txt"), "external").expect("write external file");

    let error =
        make_folder(&destination).expect_err("an existing directory must not be merged into");

    assert_eq!(error.kind, ErrorKind::Exists);
    assert_eq!(
        fs::read_to_string(destination.join("external.txt")).expect("read external file"),
        "external"
    );
}

#[test]
fn a_cancelled_replacement_keeps_the_destination_and_leaves_no_stage() {
    let root = Scratch::new("overwrite-copy-cancel");
    let source = root.join("source.txt");
    let destination = root.join("destination.txt");
    fs::write(&source, "complete replacement").expect("write source");
    fs::write(&destination, "original destination").expect("write destination");

    let error = copy_all(
        &[item(&source, &destination, true, Symlinks::Preserve)],
        |_| {},
        |_| {
            if stages(&root).is_empty() {
                Ok(())
            } else {
                Err(cancelled_at(&source))
            }
        },
    )
    .expect_err("overwrite should stop before committing the staged copy");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(
        fs::read_to_string(&destination).expect("read original destination"),
        "original destination"
    );
    assert_eq!(
        fs::read_to_string(&source).expect("source should remain"),
        "complete replacement"
    );
    assert!(
        stages(&root).is_empty(),
        "cancelled overwrite left a Phyle temporary item"
    );
}

#[test]
fn a_failed_replacement_write_keeps_the_destination_and_leaves_no_stage() {
    let root = Scratch::new("overwrite-copy-write-fault");
    let source = root.join("source.txt");
    let destination = root.join("destination.txt");
    fs::write(&source, "complete replacement").expect("write source");
    fs::write(&destination, "original destination").expect("write destination");
    let metadata = fs::metadata(&source).expect("source metadata");
    let mut walk = Walk::new(|_: Progress| {}, |_: Option<&Path>| Ok(()));

    let error = walk
        .write_file_with(
            &source,
            &destination,
            &metadata,
            true,
            |_walk, _reader, writer| {
                writer
                    .write_all(b"partial replacement")
                    .expect("stage partial data");
                Err(
                    Error::new(ErrorKind::Io, "Injected destination write failure.")
                        .at(Scratch::text(&destination)),
                )
            },
        )
        .expect_err("injected write failure should abort replacement");

    assert_eq!(error.kind, ErrorKind::Io);
    assert_eq!(
        fs::read_to_string(&destination).expect("read original destination"),
        "original destination"
    );
    assert!(
        stages(&root).is_empty(),
        "failed overwrite left a Phyle temporary item"
    );
}

#[test]
fn a_complete_replacement_is_placed_and_leaves_no_stage() {
    let root = Scratch::new("overwrite-copy-commit");
    let source = root.join("source.txt");
    let destination = root.join("destination.txt");
    fs::write(&source, "complete replacement").expect("write source");
    fs::write(&destination, "original destination").expect("write destination");

    copy_all(
        &[item(&source, &destination, true, Symlinks::Preserve)],
        |_| {},
        |_| Ok(()),
    )
    .expect("commit staged overwrite");

    assert_eq!(
        fs::read_to_string(&destination).expect("read replacement"),
        "complete replacement"
    );
    assert!(
        stages(&root).is_empty(),
        "successful overwrite left a Phyle temporary item"
    );
}

#[test]
fn a_moved_item_that_cannot_be_placed_keeps_the_destination() {
    let root = Scratch::new("move-commit-fault");
    let destination = root.join("destination.txt");
    fs::write(&destination, "original destination").expect("write destination");
    let staged = root.join(format!(".phyle-move-{}-injected.tmp", std::process::id()));
    fs::write(&staged, "complete replacement").expect("write staged move");

    let error = place_moved_with(&staged, &destination, true, |_from, _to| {
        Err(denied("injected final placement failure"))
    })
    .expect_err("injected placement failure should abort move");

    assert_eq!(error.kind, ErrorKind::Denied);
    assert_eq!(
        fs::read_to_string(&destination).expect("read original destination"),
        "original destination"
    );
    assert!(
        stages(&root).is_empty(),
        "failed move placement left a Phyle temporary item"
    );
}

#[test]
fn placing_without_replacing_never_clobbers_a_late_destination() {
    let root = Scratch::new("move-late-destination");
    let destination = root.join("destination.txt");
    let staged = root.join(format!(
        ".phyle-move-{}-late-destination.tmp",
        std::process::id()
    ));
    fs::write(&staged, "staged move").expect("write staged move");

    let error = place_moved_with(&staged, &destination, false, |from, to| {
        // Another process wins the race after the existence check but before
        // the rename itself.
        fs::write(to, "racing destination")?;
        commit(from, to, false)
    })
    .expect_err("no-overwrite placement must not clobber a late destination");

    assert_eq!(error.kind, ErrorKind::Exists);
    assert_eq!(
        fs::read_to_string(&destination).expect("read racing destination"),
        "racing destination"
    );
    assert!(
        stages(&root).is_empty(),
        "no-clobber failure left a Phyle temporary item"
    );
}

#[test]
fn stage_names_stay_unique_across_threads() {
    let root = Scratch::new("parallel-temporary-paths");
    let destination = root.join("destination.txt");
    let paths = Mutex::new(Vec::new());

    std::thread::scope(|scope| {
        for _ in 0..64 {
            scope.spawn(|| {
                let path = sibling(&destination, "copy").expect("stage path");
                paths.lock().expect("path lock").push(path);
            });
        }
    });

    let paths = paths.into_inner().expect("collected paths");
    let unique: HashSet<_> = paths.iter().collect();
    assert_eq!(unique.len(), paths.len());
    assert!(stages(&root).is_empty());
}

fn links(root: &Path) -> (PathBuf, PathBuf) {
    let source = root.join("source-link");
    let destination = root.join("destination-link");
    fs::write(root.join("old-target.txt"), "old").expect("write old target");
    fs::write(root.join("new-target.txt"), "new").expect("write new target");
    std::os::unix::fs::symlink("new-target.txt", &source).expect("create source link");
    std::os::unix::fs::symlink("old-target.txt", &destination).expect("create destination link");
    (source, destination)
}

#[test]
fn a_link_replacement_that_cannot_be_placed_keeps_the_old_link() {
    let root = Scratch::new("symlink-commit-fault");
    let (source, destination) = links(&root);

    let error = copy_link_with(&source, &destination, true, |_from, _to| {
        Err(denied("injected symlink placement failure"))
    })
    .expect_err("injected placement failure should preserve destination link");

    assert_eq!(error.kind, ErrorKind::Denied);
    assert_eq!(
        fs::read_link(&destination).expect("read destination link"),
        PathBuf::from("old-target.txt")
    );
    assert_eq!(
        fs::read_to_string(&destination).expect("read old link target"),
        "old"
    );
    assert!(
        stages(&root).is_empty(),
        "failed symlink replacement left a Phyle temporary item"
    );
}

#[test]
fn a_link_replacement_is_placed_and_leaves_no_stage() {
    let root = Scratch::new("symlink-overwrite-commit");
    let (source, destination) = links(&root);

    copy_link(&source, &destination, true).expect("replace preserved symlink");

    assert_eq!(
        fs::read_link(&destination).expect("read destination link"),
        PathBuf::from("new-target.txt")
    );
    assert_eq!(
        fs::read_to_string(&destination).expect("read new link target"),
        "new"
    );
    assert!(
        stages(&root).is_empty(),
        "successful symlink overwrite left a Phyle temporary item"
    );
}

#[test]
fn only_exdev_counts_as_crossing_devices() {
    assert_eq!(libc::EXDEV, 18);
    assert!(crosses_devices(&std::io::Error::from_raw_os_error(18)));
    assert!(!crosses_devices(&std::io::Error::from_raw_os_error(
        libc::ENOENT
    )));
    assert!(!crosses_devices(&std::io::Error::from_raw_os_error(
        libc::EPERM
    )));
    assert!(!crosses_devices(&std::io::Error::other(
        "Invalid cross-device link (os error 18)"
    )));
}

#[test]
fn deleting_a_symlinked_folder_removes_only_the_link() {
    let root = Scratch::new("delete-path");
    let folder = root.join("folder");
    let link = root.join("link");
    fs::create_dir_all(folder.join("nested")).expect("create folder");
    fs::write(folder.join("nested/file.txt"), "keep").expect("write file");
    std::os::unix::fs::symlink(&folder, &link).expect("create link");

    local::remove(&link).expect("delete link");
    assert!(fs::symlink_metadata(&link).is_err());
    assert!(folder.join("nested/file.txt").exists());

    local::remove(&folder).expect("delete folder tree");
    assert!(!folder.exists());

    let error = local::remove(&folder).expect_err("already gone");
    assert_eq!(error.kind, ErrorKind::Io);
    assert!(error
        .message
        .starts_with("Unable to read item before delete: "));
    assert_eq!(error.path, Some(Scratch::text(&folder)));
}

#[test]
fn discarding_a_stage_removes_trees_and_links_and_ignores_missing_paths() {
    let root = Scratch::new("cleanup-partial");
    let target = root.join("target");
    let link = root.join("link");
    let tree = root.join("tree");
    fs::create_dir_all(&target).expect("create target");
    fs::create_dir_all(tree.join("a/b")).expect("create tree");
    fs::write(tree.join("a/b/c.txt"), "x").expect("write file");
    std::os::unix::fs::symlink(&target, &link).expect("create link");

    discard(&link);
    discard(&tree);
    discard(&root.join("never-existed"));

    assert!(fs::symlink_metadata(&link).is_err());
    assert!(target.is_dir());
    assert!(!tree.exists());
}

#[test]
fn stages_are_hidden_siblings_named_for_the_operation() {
    let root = Scratch::new("temporary-names");
    let destination = root.join("report.txt");
    let prefix = format!(".phyle-copy-{}-", std::process::id());

    let copy = sibling(&destination, "copy").expect("copy path");
    let again = sibling(&destination, "copy").expect("second copy path");
    let moved = sibling(&destination, "move").expect("move path");

    assert_eq!(copy.parent(), Some(&*root));
    let name = copy
        .file_name()
        .expect("name")
        .to_string_lossy()
        .into_owned();
    assert!(name.starts_with(&prefix), "{name}");
    assert!(name.ends_with("-0.tmp"), "{name}");
    assert_ne!(copy, again);
    assert!(!copy.exists());
    assert!(moved
        .file_name()
        .expect("name")
        .to_string_lossy()
        .starts_with(&format!(".phyle-move-{}-", std::process::id())));

    let bare = sibling(Path::new("bare.txt"), "copy").expect("bare name");
    assert_eq!(bare.parent(), Some(Path::new("")));
}
