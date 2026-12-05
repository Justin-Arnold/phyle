use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::set_mode;
use crate::backend::scratch::Scratch;
use crate::backend::{Backend, LocalFs};
use crate::error::ErrorKind;

fn mode_of(path: &std::path::Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o777
}

#[test]
fn a_new_file_is_empty_and_never_replaces_an_existing_one() {
    let root = Scratch::new("create-file");
    let target = root.join("notes.txt");

    LocalFs
        .create_file(&Scratch::text(&target))
        .expect("create empty file");
    assert!(target.is_file());
    assert_eq!(fs::read_to_string(&target).expect("read created file"), "");

    // A second create must not truncate the now-populated file.
    fs::write(&target, "keep me").expect("write content");
    let error = LocalFs
        .create_file(&Scratch::text(&target))
        .expect_err("create should refuse an existing path");
    assert_eq!(error.kind, ErrorKind::Io);
    assert_eq!(
        fs::read_to_string(&target).expect("read preserved file"),
        "keep me"
    );
}

#[test]
fn recursive_chmod_keeps_subfolders_searchable() {
    let root = Scratch::new("set-perms");

    // One file takes exactly the mode given.
    let file = root.join("f.txt");
    fs::write(&file, "x").expect("write file");
    LocalFs
        .chmod(&Scratch::text(&file), 0o640, false)
        .expect("chmod file");
    assert_eq!(mode_of(&file), 0o640);

    // Recursive with a mode without execute (0o644): files get it as given,
    // but subfolders gain search (0o755) so the tree stays navigable. Changing
    // the deepest items first means the lost search bit can't block the walk.
    let folder = root.join("d");
    let sub = folder.join("sub");
    fs::create_dir_all(&sub).expect("nested folders");
    let inner = sub.join("g.txt");
    fs::write(&inner, "y").expect("write inner");

    LocalFs
        .chmod(&Scratch::text(&folder), 0o644, true)
        .expect("recursive chmod");

    assert_eq!(
        mode_of(&folder),
        0o644,
        "the top folder keeps the mode given"
    );

    // Give the top folder search back so the test can look inside it.
    set_mode(&folder, 0o755);

    assert_eq!(mode_of(&sub), 0o755, "a subfolder gains search");
    assert_eq!(mode_of(&inner), 0o644, "a nested file gets the mode given");
}

#[test]
fn rename_moves_an_item_to_its_new_name() {
    let root = Scratch::new("rename");
    let from = root.join("old.txt");
    let to = root.join("new.txt");
    fs::write(&from, "data").expect("write source");

    LocalFs
        .rename(&Scratch::text(&from), &Scratch::text(&to))
        .expect("rename");

    assert!(!from.exists());
    assert_eq!(fs::read_to_string(&to).expect("read renamed"), "data");
}

#[test]
fn rename_onto_an_existing_file_replaces_it_without_asking() {
    let root = Scratch::new("rename-replace");
    let from = root.join("incoming.txt");
    let to = root.join("existing.txt");
    fs::write(&from, "incoming").expect("write source");
    fs::write(&to, "existing").expect("write destination");

    LocalFs
        .rename(&Scratch::text(&from), &Scratch::text(&to))
        .expect("rename replaces");

    assert!(!from.exists());
    assert_eq!(
        fs::read_to_string(&to).expect("read destination"),
        "incoming"
    );
}

#[test]
fn rename_errors_name_the_source_path() {
    let root = Scratch::new("rename-errors");

    let missing = root.join("missing");
    let error = LocalFs
        .rename(&Scratch::text(&missing), &Scratch::text(&root.join("x")))
        .expect_err("missing source");
    assert_eq!(error.kind, ErrorKind::Io);
    assert!(error.message.starts_with("Unable to rename item: "));
    assert_eq!(error.path, Some(Scratch::text(&missing)));

    let from = root.join("from");
    let to = root.join("to");
    fs::create_dir_all(&from).expect("create source folder");
    fs::create_dir_all(&to).expect("create destination folder");
    fs::write(to.join("keep.txt"), "keep").expect("write destination child");
    let error = LocalFs
        .rename(&Scratch::text(&from), &Scratch::text(&to))
        .expect_err("non-empty folder destination");
    assert_eq!(error.kind, ErrorKind::Io);
    assert_eq!(error.path, Some(Scratch::text(&from)));
    assert!(to.join("keep.txt").exists());
}

#[test]
fn delete_removes_files_and_whole_folders() {
    let root = Scratch::new("delete");
    let file = root.join("file.txt");
    let folder = root.join("folder");
    fs::write(&file, "x").expect("write file");
    fs::create_dir_all(folder.join("a/b")).expect("create folder");
    fs::write(folder.join("a/b/c.txt"), "x").expect("write nested");

    LocalFs.delete(&Scratch::text(&file)).expect("delete file");
    LocalFs
        .delete(&Scratch::text(&folder))
        .expect("delete folder");

    assert!(!file.exists());
    assert!(!folder.exists());
}

#[test]
fn deleting_a_symlink_to_a_folder_keeps_the_folder() {
    let root = Scratch::new("delete-symlink");
    let folder = root.join("folder");
    let link = root.join("link");
    fs::create_dir_all(&folder).expect("create folder");
    fs::write(folder.join("keep.txt"), "keep").expect("write child");
    std::os::unix::fs::symlink(&folder, &link).expect("create link");

    LocalFs.delete(&Scratch::text(&link)).expect("delete link");

    assert!(fs::symlink_metadata(&link).is_err());
    assert!(folder.join("keep.txt").exists());
}

#[test]
fn deleting_a_missing_path_is_an_io_error() {
    let root = Scratch::new("delete-missing");
    let missing = root.join("missing");

    let error = LocalFs
        .delete(&Scratch::text(&missing))
        .expect_err("missing path");

    assert_eq!(error.kind, ErrorKind::Io);
    assert!(error
        .message
        .starts_with("Unable to read item before delete: "));
    assert_eq!(error.path, Some(Scratch::text(&missing)));
}
