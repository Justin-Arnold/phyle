//! What archives make shows only once complete: an entry copied out, an
//! archive unpacked, and one packed.

use std::cell::Cell;

use super::*;
use crate::archive::{pack_staged, ArchiveRef};
use crate::error::{Error, ErrorKind};

/// The hidden `.phyle-…` items in `folder`.
fn stages(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .expect("read test folder")
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".phyle-"))
        .map(|entry| entry.path())
        .collect()
}

fn fresh(name: &str) -> PathBuf {
    let root = test_root(name);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    root
}

fn folder_zip(path: &Path) {
    write_zip_entries(
        path,
        &[
            ("photos/", None),
            ("photos/a.txt", Some(b"a")),
            ("photos/b.txt", Some(b"b")),
            ("photos/deep/c.txt", Some(b"c")),
        ],
    );
}

#[test]
fn a_folder_copied_out_shows_only_once_complete_under_the_jobs_stage() {
    let root = fresh("staged-copy-out");
    let archive = root.join("pack.zip");
    folder_zip(&archive);
    let destination = root.join("photos");
    let entry = ArchiveRef {
        file: archive.clone(),
        inner: "photos".into(),
    };
    let seen = Cell::new(0);

    entry
        .extract_each(
            &destination,
            false,
            Some(".phyle-copy-1-0.tmp"),
            |shown| {
                assert!(!destination.exists(), "the folder showed half copied");
                assert!(!shown.to_string_lossy().contains(".phyle-"), "{shown:?}");
                if root.join(".phyle-copy-1-0.tmp").exists() {
                    seen.set(seen.get() + 1);
                }
                Ok(())
            },
            |_| Ok(()),
        )
        .expect("copied out");

    assert!(seen.get() > 0, "the copy never went through its stage");
    assert_eq!(
        fs::read_to_string(destination.join("deep/c.txt")).expect("c"),
        "c"
    );
    assert!(stages(&root).is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_cancelled_copy_out_leaves_nothing() {
    let root = fresh("staged-copy-out-cancel");
    let archive = root.join("pack.zip");
    folder_zip(&archive);
    let destination = root.join("photos");
    let entry = ArchiveRef {
        file: archive.clone(),
        inner: "photos".into(),
    };
    let calls = Cell::new(0);

    let error = entry
        .extract_each(
            &destination,
            false,
            None,
            |_| {
                calls.set(calls.get() + 1);
                if calls.get() > 2 {
                    Err(Error::new(ErrorKind::Cancelled, "Cancelled."))
                } else {
                    Ok(())
                }
            },
            |_| Ok(()),
        )
        .expect_err("cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(!destination.exists());
    assert!(stages(&root).is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_unpacked_archive_takes_its_folders_name_only_once_complete() {
    let root = fresh("staged-unpack");
    let archive = root.join("photos.zip");
    folder_zip(&archive);
    let out = root.join("out");
    let checks = Cell::new(0);

    let folders = unpack(
        &[path_string(&archive)],
        &path_string(&out),
        |_| Some(".phyle-extract-1-0.tmp".into()),
        |progress| {
            // The last report, all done, comes once it's in place.
            if out.exists() && progress.processed_entries < progress.total_entries {
                assert!(
                    !out.join("photos").exists(),
                    "the folder showed half unpacked"
                );
                if let Some(path) = progress.current_path {
                    assert!(!path.contains(".phyle-"), "{path}");
                }
                checks.set(checks.get() + 1);
            }
        },
        || false,
    )
    .expect("unpacked");

    assert!(checks.get() > 0);
    assert_eq!(folders, [path_string(&out.join("photos"))]);
    assert!(out.join("photos/photos/deep/c.txt").exists());
    assert!(stages(&out).is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_unpacked_archive_takes_the_next_name_when_its_own_was_taken_meanwhile() {
    let root = fresh("staged-unpack-taken");
    let archive = root.join("photos.zip");
    folder_zip(&archive);
    let out = root.join("out");

    let folders = unpack(
        &[path_string(&archive)],
        &path_string(&out),
        |_| None,
        |_| {
            if out.exists() && !out.join("photos").exists() {
                fs::create_dir(out.join("photos")).expect("someone else's folder");
            }
        },
        || false,
    )
    .expect("unpacked");

    assert_eq!(folders, [path_string(&out.join("photos 2"))]);
    assert!(out.join("photos 2/photos/a.txt").exists());
    assert_eq!(fs::read_dir(out.join("photos")).expect("kept").count(), 0);
    assert!(stages(&out).is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_cancelled_unpack_leaves_nothing() {
    let root = fresh("staged-unpack-cancel");
    let archive = root.join("photos.zip");
    folder_zip(&archive);
    let out = root.join("out");
    let asked = Cell::new(0);

    let error = unpack(
        &[path_string(&archive)],
        &path_string(&out),
        |_| Some(".phyle-extract-1-0.tmp".into()),
        |_| {},
        || {
            asked.set(asked.get() + 1);
            asked.get() > 4
        },
    )
    .expect_err("cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(fs::read_dir(&out).expect("out").count(), 0);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_replaced_archive_stays_until_the_new_one_is_written() {
    let root = fresh("staged-pack");
    let source = root.join("notes.txt");
    fs::write(&source, "notes".repeat(1000)).expect("source");
    let destination = root.join("notes.zip");
    fs::write(&destination, "the old archive").expect("old");
    let checks = Cell::new(0);

    pack_staged(
        &[path_string(&source)],
        &path_string(&destination),
        true,
        &PackOptions::default(),
        Some(".phyle-archive-1.tmp"),
        |_| {},
        |_| {
            assert_eq!(
                fs::read_to_string(&destination).expect("old"),
                "the old archive"
            );
            checks.set(checks.get() + 1);
        },
        || false,
    )
    .expect("packed");

    assert!(checks.get() > 0);
    assert_ne!(fs::read(&destination).expect("new"), b"the old archive");
    assert!(stages(&root).is_empty());

    // A cancel keeps the archive there.
    let error = pack_staged(
        &[path_string(&source)],
        &path_string(&destination),
        true,
        &PackOptions::default(),
        Some(".phyle-archive-2.tmp"),
        |_| {},
        |_| {},
        || true,
    )
    .expect_err("cancelled");
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(fs::metadata(&destination).expect("kept").len() > 20);
    assert!(stages(&root).is_empty());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_pack_that_fails_partway_leaves_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let root = fresh("staged-pack-failed");
    let folder = root.join("notes");
    fs::create_dir_all(&folder).expect("folder");
    fs::write(folder.join("a.txt"), "a".repeat(100_000)).expect("a");
    let unreadable = folder.join("b.txt");
    fs::write(&unreadable, "b").expect("b");
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).expect("chmod");
    let destination = root.join("notes.zip");

    let result = pack_staged(
        &[path_string(&folder)],
        &path_string(&destination),
        false,
        &PackOptions::default(),
        Some(".phyle-archive-1.tmp"),
        |_| {},
        |_| {},
        || false,
    );

    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o644)).expect("chmod back");
    let error = result.expect_err("an unreadable file fails the pack");
    assert_ne!(error.kind, ErrorKind::Cancelled);
    assert!(!destination.exists());
    assert!(stages(&root).is_empty());
    let _ = fs::remove_dir_all(&root);
}
