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
        fs::write(path.join("copy/file.txt"), "x").unwrap();
    };
    let ours = remote.join(format!("{pid}-{start}"));
    let reused = remote.join(format!("{pid}-{}", start + 1));
    let gone = archive.join(format!("{GONE}-{start}"));
    let old_running = remote.join(format!("{pid}-1765000000000000000"));
    let old_gone = archive.join(format!("{GONE}-1765000000000000000"));
    let other = remote.join("notes");
    for path in [&ours, &reused, &gone, &old_running, &old_gone, &other] {
        made(path);
    }

    sweep_in(&temp, started);

    assert!(ours.join("copy/file.txt").exists(), "ours is kept");
    assert!(!reused.exists(), "a pid used again by another process");
    assert!(!gone.exists());
    assert!(old_running.exists(), "an old name whose pid still runs");
    assert!(!old_gone.exists());
    assert!(other.exists(), "a name not ours to judge");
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
    let first = new_folder(Kind::Archive).unwrap();
    let second = new_folder(Kind::Archive).unwrap();
    assert_ne!(first, second);
    assert_eq!(
        first.parent(),
        Some(own_folder(&std::env::temp_dir(), Kind::Archive).as_path())
    );
    assert_eq!(fs::read_dir(&first).unwrap().count(), 0);
    discard(&first.join("file"));
    discard(&second.join("file"));
    assert!(!first.exists() && !second.exists());
}
