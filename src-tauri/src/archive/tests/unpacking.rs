//! Unpacking whole archives: safety, permissions, folder names and
//! cancelling.

use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;

use zip::write::FileOptions;
use zip::{ZipArchive, ZipWriter};

use super::*;
use crate::archive::unpack::free_folder;
use crate::archive::PackFormat;
use crate::error::ErrorKind;

#[test]
fn rejects_unsafe_extraction_paths() {
    let root = test_root("unsafe-path");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");

    let archive_path = root.join("unsafe.zip");
    let archive_file = File::create(&archive_path).expect("create unsafe archive");
    let mut archive = ZipWriter::new(archive_file);
    archive
        .start_file("../escape.txt", FileOptions::default())
        .expect("add unsafe entry");
    archive.write_all(b"bad").expect("write unsafe entry");
    archive.finish().expect("finish unsafe archive");

    let error = unpack_quietly(
        &[path_string(&archive_path)],
        &path_string(&root.join("out")),
    )
    .expect_err("unsafe archive should be rejected");

    assert_eq!(error.kind, ErrorKind::UnsafeArchiveEntry);
    assert!(!root.join("escape.txt").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn extracting_a_whole_zip_restores_file_permission_bits() {
    let root = test_root("zip-permissions");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    let tool = root.join("tool.sh");
    fs::write(&tool, "#!/bin/sh\n").expect("write tool");
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o750)).expect("set tool mode");
    let private = root.join("private.txt");
    fs::write(&private, "secret").expect("write private file");
    fs::set_permissions(&private, fs::Permissions::from_mode(0o600)).expect("set private mode");
    let archive_path = root.join("bundle.zip");
    pack_quietly(
        &[path_string(&tool), path_string(&private)],
        &path_string(&archive_path),
        &PackOptions::default(),
    )
    .expect("create archive");

    {
        let mut archive =
            ZipArchive::new(File::open(&archive_path).expect("open zip")).expect("read zip");
        assert_eq!(
            archive.by_name("tool.sh").expect("tool entry").unix_mode(),
            Some(0o100750)
        );
    }

    let extracted = unpack_quietly(
        &[path_string(&archive_path)],
        &path_string(&root.join("out")),
    )
    .expect("extract archive");
    let target = PathBuf::from(&extracted[0]);

    assert_eq!(file_mode(&target.join("tool.sh")), 0o750);
    assert_eq!(file_mode(&target.join("private.txt")), 0o600);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn extracting_into_a_taken_folder_name_picks_the_next_number() {
    let root = test_root("unique-extract");
    let _ = fs::remove_dir_all(&root);
    let archive_path = write_two_file_zip(&root);
    let output_root = root.join("out");
    fs::create_dir_all(&output_root).expect("create output");
    fs::write(output_root.join("bundle"), "a file already has the name")
        .expect("write squatting file");

    let first = unpack_quietly(&[path_string(&archive_path)], &path_string(&output_root))
        .expect("first extract");
    let second = unpack_quietly(&[path_string(&archive_path)], &path_string(&output_root))
        .expect("second extract");
    let both = unpack_quietly(
        &[path_string(&archive_path), path_string(&archive_path)],
        &path_string(&output_root),
    )
    .expect("extract the same archive twice in one call");

    assert_eq!(first, vec![path_string(&output_root.join("bundle 2"))]);
    assert_eq!(second, vec![path_string(&output_root.join("bundle 3"))]);
    assert_eq!(
        both,
        vec![
            path_string(&output_root.join("bundle 4")),
            path_string(&output_root.join("bundle 5")),
        ]
    );
    assert_eq!(
        fs::read_to_string(output_root.join("bundle")).expect("read squatting file"),
        "a file already has the name"
    );
    assert_eq!(
        fs::read_to_string(output_root.join("bundle 3").join("note.txt"))
            .expect("read extracted note"),
        "hello"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn free_folder_strips_known_suffixes_and_falls_back_to_archive() {
    let parent = test_root("unique-names");
    let _ = fs::remove_dir_all(&parent);
    fs::create_dir_all(&parent).expect("create parent");

    let cases = [
        ("/x/My Photos.TAR.GZ", "My Photos"),
        ("/x/a.tgz", "a"),
        ("/x/a.tzst", "a"),
        ("/x/b.tar.zst", "b"),
        ("/x/c.7z", "c"),
        ("/x/d.tar", "d"),
        ("/x/v1.2.zip", "v1.2"),
        ("/x/ spaced .zip", "spaced"),
        ("/x/a\\b.zip", "a_b"),
        ("/x/.zip", "Archive"),
        ("/x/...zip", "Archive"),
        ("/x/.hidden.zip", "hidden"),
        ("/x/notes.rar", "Archive"),
        ("/x/bundle.tar.bz2", "Archive"),
    ];

    for (archive, expected) in cases {
        assert_eq!(
            free_folder(&parent, Path::new(archive)).expect("pick name"),
            parent.join(expected),
            "{archive}"
        );
    }

    let _ = fs::remove_dir_all(&parent);
}

#[test]
fn free_folder_gives_up_after_999_names() {
    let parent = test_root("unique-exhausted");
    let _ = fs::remove_dir_all(&parent);
    fs::create_dir_all(parent.join("bundle")).expect("create first taken name");

    for index in 2..999 {
        fs::create_dir(parent.join(format!("bundle {index}"))).expect("create taken name");
    }
    assert_eq!(
        free_folder(&parent, Path::new("bundle.zip")).expect("one name left"),
        parent.join("bundle 999")
    );

    fs::create_dir(parent.join("bundle 999")).expect("take the last name");
    let error = free_folder(&parent, Path::new("bundle.zip")).expect_err("every name is taken");
    assert_eq!(error.kind, ErrorKind::Io);
    assert_eq!(error.path, Some(path_string(&parent)));

    let _ = fs::remove_dir_all(&parent);
}

#[test]
fn cancelling_a_zip_extract_after_the_first_entry_removes_the_partial_folder() {
    let root = test_root("cancel-zip-extract");
    let _ = fs::remove_dir_all(&root);
    let archive_path = write_two_file_zip(&root);
    let output_root = root.join("out");
    let cancel = std::cell::Cell::new(false);
    let mut highest_processed = 0;
    let mut cancel_checks = 0;

    let error = unpack(
        &[path_string(&archive_path)],
        &path_string(&output_root),
        |_| None,
        |progress| {
            highest_processed = highest_processed.max(progress.processed_entries);
            if progress.processed_entries >= 1 {
                cancel.set(true);
            }
        },
        || {
            cancel_checks += 1;
            cancel.get()
        },
    )
    .expect_err("extract should be cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.message, "The file operation was cancelled.");
    assert_eq!(error.path, Some(path_string(&archive_path)));
    assert_eq!(highest_processed, 1);
    // measure: archive + 3 entries; extract: note entry + two copy reads, then the next entry
    assert_eq!(cancel_checks, 8);
    assert!(output_root.is_dir());
    assert!(!output_root.join("bundle").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cancelling_a_sevenz_extract_after_the_first_entry_removes_the_partial_folder() {
    let root = test_root("cancel-sevenz-extract");
    let _ = fs::remove_dir_all(&root);
    let source = write_nested_source(&root);
    let archive_path = root.join("bundle.7z");
    pack_quietly(
        &[path_string(&source)],
        &path_string(&archive_path),
        &PackOptions {
            format: PackFormat::SevenZ,
            ..PackOptions::default()
        },
    )
    .expect("create 7z archive");
    let output_root = root.join("out");
    let cancel = std::cell::Cell::new(false);
    let mut highest_processed = 0;

    let error = unpack(
        &[path_string(&archive_path)],
        &path_string(&output_root),
        |_| None,
        |progress| {
            highest_processed = highest_processed.max(progress.processed_entries);
            if progress.processed_entries >= 1 {
                cancel.set(true);
            }
        },
        || cancel.get(),
    )
    .expect_err("extract should be cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.path, Some(path_string(&archive_path)));
    assert_eq!(highest_processed, 1);
    assert!(output_root.is_dir());
    assert!(!output_root.join("bundle").exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_zip_entry_that_climbs_back_with_dotdot_is_refused_as_browsing_refuses_it() {
    let root = test_root("unsafe-dotdot");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    let archive_path = root.join("dotdot.zip");
    let mut archive = ZipWriter::new(File::create(&archive_path).expect("create archive"));
    archive
        .start_file("a/../b.txt", FileOptions::default())
        .expect("add entry");
    archive.write_all(b"sly").expect("write entry");
    archive.finish().expect("finish archive");

    let error = unpack_quietly(
        &[path_string(&archive_path)],
        &path_string(&root.join("out")),
    )
    .expect_err("the archive is refused");

    assert_eq!(error.kind, ErrorKind::UnsafeArchiveEntry);
    assert!(!root.join("out/dotdot/b.txt").exists());
    assert!(!root.join("out/dotdot/a").exists());
    let _ = fs::remove_dir_all(&root);
}
