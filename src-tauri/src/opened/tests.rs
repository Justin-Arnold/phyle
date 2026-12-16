//! Tests of opened copies: this Phyle's own folder, discarding a copy, and
//! sweeping away the copies of Phyles that have gone.

use std::fs;

use super::*;
use crate::backend::scratch::Scratch;

/// A pid above the kernel's highest, so never running.
const GONE: u32 = 4_194_304;

#[test]
fn this_process_has_a_start_and_a_missing_one_has_none() {
    let start = started(std::process::id()).expect("our own start");
    assert!(start > 0);
    assert_eq!(
        started(std::process::id()),
        Some(start),
        "it doesn't change"
    );
    assert_eq!(started(GONE), None);
}

#[test]
fn copies_of_phyles_that_have_gone_are_swept_and_the_rest_kept() {
    let temp = Scratch::new("opened-sweep");
    let pid = std::process::id();
    let start = started(pid).unwrap();
    let remote = temp.join("phyle-remote-open");
    let archive = temp.join("phyle-archive-open");
    let made = |path: &std::path::Path| {
        fs::create_dir_all(path.join("copy")).unwrap();
        for folder in [path, path.parent().unwrap()] {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::write(path.join("copy/file.txt"), "x").unwrap();
    };
    let ours = remote.join(format!("{pid}-{start}"));
    let reused = remote.join(format!("{pid}-{}", start + 1));
    let gone = archive.join(format!("{GONE}-{start}"));
    let old_running = remote.join(format!("{pid}-1765000000000000000"));
    let old_gone = archive.join(format!("{GONE}-1765000000000000000"));
    let other = remote.join("notes");
    let workspace = temp.join("workspaces").join(format!("{GONE}-{start}"));
    for path in [
        &ours,
        &reused,
        &gone,
        &old_running,
        &old_gone,
        &other,
        &workspace,
    ] {
        made(path);
    }

    sweep_in(&temp, started);

    assert!(ours.join("copy/file.txt").exists(), "ours is kept");
    assert!(!reused.exists(), "a pid used again by another process");
    assert!(!gone.exists());
    assert!(old_running.exists(), "an old name whose pid still runs");
    assert!(!old_gone.exists());
    assert!(!workspace.exists());
    assert!(other.exists(), "a name not ours to judge");
}

#[test]
fn cleanup_skips_symlinks_and_writable_legacy_folders() {
    let temp = Scratch::new("opened-sweep-unsafe");
    let outside = temp.join("outside");
    let gone = outside.join(format!("{GONE}-1"));
    storage::mkdir(&outside).unwrap();
    storage::mkdir(&gone).unwrap();
    std::os::unix::fs::symlink(&outside, temp.join(Kind::Remote.folder())).unwrap();
    sweep_in(&temp, started);
    assert!(gone.exists());
    fs::set_permissions(&outside, fs::Permissions::from_mode(0o777)).unwrap();
    sweep_kind(&outside, started);
    assert!(gone.exists());
}

#[test]
fn a_workspace_is_private_and_discarding_one_copy_cannot_remove_its_neighbours() {
    let workspace = crate::remote::staging::Workspace::new().unwrap();
    let path = workspace.path().to_path_buf();
    for dir in path.ancestors().take(4) {
        assert_eq!(
            fs::metadata(dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    let one = workspace.child("one");
    let two = workspace.child("two");
    fs::write(&one, "one").unwrap();
    fs::write(&two, "two").unwrap();
    discard(&one);
    assert!(two.exists());
    drop(workspace);
    assert!(!path.exists());
}

#[test]
fn a_copy_is_discarded_only_from_this_phyles_own_folder() {
    let temp = Scratch::new("opened-discard");
    let mine = own_folder(&temp, Kind::Remote).join("1-abc");
    fs::create_dir_all(&mine).unwrap();
    fs::write(mine.join("file.txt"), "x").unwrap();
    let elsewhere = temp.join("elsewhere/1-abc");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::write(elsewhere.join("file.txt"), "x").unwrap();

    discard_in(&temp, &elsewhere.join("file.txt"));
    discard_in(&temp, &own_folder(&temp, Kind::Remote).join("file.txt"));
    assert!(elsewhere.join("file.txt").exists());
    assert!(
        own_folder(&temp, Kind::Remote).exists(),
        "never the whole folder"
    );

    discard_in(&temp, &mine.join("file.txt"));
    assert!(!mine.exists());
}

#[test]
fn each_new_folder_is_empty_and_its_own() {
    let first = new_folder(Kind::Archive, None).unwrap();
    let second = new_folder(Kind::Archive, None).unwrap();
    assert_ne!(first, second);
    assert_eq!(
        first.parent(),
        Some(own_folder(&storage::root(None).unwrap(), Kind::Archive).as_path())
    );
    assert_eq!(fs::read_dir(&first).unwrap().count(), 0);
    discard(&first.join("file"));
    discard(&second.join("file"));
    assert!(!first.exists() && !second.exists());
}
