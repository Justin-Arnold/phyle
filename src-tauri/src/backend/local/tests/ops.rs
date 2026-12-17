use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::set_mode;
use crate::backend::local::remove_each;
use crate::backend::scratch::Scratch;
use crate::backend::{Backend, LocalFs};
use crate::error::ErrorKind;

fn mode_of(path: &std::path::Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o7777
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
    assert_eq!(error.kind, ErrorKind::Exists);
    assert_eq!(
        fs::read_to_string(&target).expect("read preserved file"),
        "keep me"
    );
}

#[test]
fn recursive_chmod_gives_files_execute_only_when_they_had_some_and_no_setgid() {
    let root = Scratch::new("set-perms-x");
    let folder = root.join("shared");
    let sub = folder.join("sub");
    fs::create_dir_all(&sub).expect("nested folders");
    let plain = folder.join("notes.txt");
    let tool = sub.join("tool.sh");
    fs::write(&plain, "x").expect("write plain");
    fs::write(&tool, "y").expect("write tool");
    set_mode(&plain, 0o600);
    set_mode(&tool, 0o700);
    let setgid = if root.takes_setgid() { 0o2000 } else { 0 };

    LocalFs
        .chmod(&Scratch::text(&folder), 0o775 | setgid, true)
        .expect("recursive chmod");

    assert_eq!(
        mode_of(&folder),
        0o775 | setgid,
        "the top folder takes the mode"
    );
    assert_eq!(
        mode_of(&sub),
        0o775 | setgid,
        "a folder inside keeps setgid"
    );
    assert_eq!(mode_of(&plain), 0o664, "no execute, no setgid");
    assert_eq!(mode_of(&tool), 0o775, "execute kept, no setgid");

    LocalFs
        .chmod(&Scratch::text(&folder), 0o644, true)
        .expect("recursive chmod without execute");
    set_mode(&folder, 0o755);
    assert_eq!(mode_of(&sub), 0o755);
    assert_eq!(mode_of(&tool), 0o644, "the mode's execute is off");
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
fn rename_onto_an_existing_item_is_refused_and_keeps_both() {
    let root = Scratch::new("rename-refuse");
    let from = root.join("incoming.txt");
    let to = root.join("existing.txt");
    let folder = root.join("folder");
    fs::write(&from, "incoming").expect("write source");
    fs::write(&to, "existing").expect("write destination");
    fs::create_dir(&folder).expect("make folder");

    let onto_file = LocalFs
        .rename(&Scratch::text(&from), &Scratch::text(&to))
        .expect_err("a file is in the way");
    let onto_folder = LocalFs
        .rename(&Scratch::text(&from), &Scratch::text(&folder))
        .expect_err("a folder is in the way");

    assert_eq!(onto_file.kind, ErrorKind::Exists);
    assert_eq!(onto_file.path, Some(Scratch::text(&to)));
    assert_eq!(onto_folder.kind, ErrorKind::Exists);
    assert_eq!(fs::read_to_string(&from).expect("source stays"), "incoming");
    assert_eq!(
        fs::read_to_string(&to).expect("destination stays"),
        "existing"
    );
}

#[test]
fn rename_onto_a_dangling_symlink_is_refused_too() {
    let root = Scratch::new("rename-refuse-link");
    let from = root.join("incoming.txt");
    let to = root.join("link");
    fs::write(&from, "incoming").expect("write source");
    std::os::unix::fs::symlink(root.join("missing"), &to).expect("make dangling link");

    let error = LocalFs
        .rename(&Scratch::text(&from), &Scratch::text(&to))
        .expect_err("the link is in the way");

    assert_eq!(error.kind, ErrorKind::Exists);
    assert!(fs::symlink_metadata(&to)
        .expect("link stays")
        .file_type()
        .is_symlink());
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
    assert_eq!(error.kind, ErrorKind::Exists);
    assert_eq!(
        error.path,
        Some(Scratch::text(&to)),
        "a taken name names the destination"
    );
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

#[test]
fn removing_each_entry_deletes_a_whole_tree_and_reports_every_entry() {
    let root = Scratch::new("remove-each");
    let tree = root.join("tree");
    fs::create_dir_all(tree.join("a/b")).expect("make folders");
    fs::write(tree.join("top.txt"), "1").expect("write file");
    fs::write(tree.join("a/b/deep.txt"), "2").expect("write file");
    let mut removed = Vec::new();

    remove_each(&tree, |_| Ok(()), |path| removed.push(path.to_path_buf())).expect("removed");

    assert!(!tree.exists());
    assert_eq!(removed.len(), 5, "two files and three folders");
    assert_eq!(removed.last(), Some(&tree), "the folder goes last");
}

#[test]
fn removing_each_entry_never_follows_a_symlink() {
    let root = Scratch::new("remove-each-links");
    let kept = root.join("kept");
    let tree = root.join("tree");
    fs::create_dir_all(&kept).expect("make kept folder");
    fs::write(kept.join("precious.txt"), "keep").expect("write kept file");
    fs::create_dir(&tree).expect("make tree");
    std::os::unix::fs::symlink(&kept, tree.join("link")).expect("link the kept folder");

    remove_each(&tree, |_| Ok(()), |_| {}).expect("removed");

    assert!(!tree.exists());
    assert_eq!(
        fs::read_to_string(kept.join("precious.txt")).expect("kept file stays"),
        "keep"
    );
}

#[test]
fn removing_each_entry_stops_where_the_checkpoint_says_and_leaves_the_rest() {
    let root = Scratch::new("remove-each-stop");
    let tree = root.join("tree");
    fs::create_dir(&tree).expect("make tree");
    for name in ["1", "2", "3", "4"] {
        fs::write(tree.join(name), name).expect("write file");
    }
    let mut seen = 0;

    let error = remove_each(
        &tree,
        |path| {
            seen += 1;
            if seen == 3 {
                Err(crate::jobs::control::cancelled(Some(path)))
            } else {
                Ok(())
            }
        },
        |_| {},
    )
    .expect_err("stopped");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(tree.exists());
    assert_eq!(
        fs::read_dir(&tree).expect("list tree").count(),
        3,
        "one file went"
    );
}

#[test]
fn removing_each_entry_of_a_file_or_link_removes_just_it() {
    let root = Scratch::new("remove-each-file");
    let file = root.join("file.txt");
    let link = root.join("link");
    fs::write(&file, "x").expect("write file");
    std::os::unix::fs::symlink(&file, &link).expect("make link");

    remove_each(&link, |_| Ok(()), |_| {}).expect("link removed");
    assert!(file.exists());
    remove_each(&file, |_| Ok(()), |_| {}).expect("file removed");
    assert!(!file.exists());
}
