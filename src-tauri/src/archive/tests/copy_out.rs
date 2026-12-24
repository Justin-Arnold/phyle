//! Copying single entries and folders out of archives, and staging them.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;

use zip::ZipArchive;

use super::*;
use crate::archive::stage::Stage;
use crate::archive::ArchiveRef;
use crate::error::ErrorKind;

fn entry_of(file: &Path, inner: &str) -> ArchiveRef {
    ArchiveRef {
        file: file.to_path_buf(),
        inner: inner.to_string(),
    }
}

#[test]
fn archive_entry_replace_is_atomic_and_no_clobbering() {
    let root = test_root("entry-replace");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");

    let archive_path = root.join("replacement.zip");
    write_single_file_zip(&archive_path, "note.txt", b"replacement");
    let archive_entry = entry_of(&archive_path, "note.txt");
    let destination = root.join("note.txt");
    fs::write(&destination, "original").expect("write existing destination");

    let error = archive_entry
        .extract_to(&destination, false)
        .expect_err("no-clobber extraction should reject an existing destination");
    assert_eq!(error.kind, ErrorKind::Exists);
    assert_eq!(
        fs::read_to_string(&destination).expect("read preserved destination"),
        "original"
    );

    archive_entry
        .extract_to(&destination, true)
        .expect("overwrite existing destination");
    assert_eq!(
        fs::read_to_string(&destination).expect("read replaced destination"),
        "replacement"
    );
    assert_no_extract_stages(&root);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn archive_stage_no_clobber_preserves_a_late_destination() {
    let root = test_root("stage-no-clobber-race");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");

    let destination = root.join("note.txt");
    let (stage, mut staged_file) = Stage::create(&destination).expect("create archive stage");
    staged_file
        .write_all(b"replacement")
        .expect("write staged replacement");
    staged_file.sync_all().expect("sync staged replacement");
    drop(staged_file);

    fs::write(&destination, "contender").expect("create late destination");
    let error = stage
        .commit(&destination, false)
        .expect_err("no-clobber commit should reject the late destination");

    assert_eq!(error.kind, ErrorKind::Exists);
    assert_eq!(
        fs::read_to_string(&destination).expect("read late destination"),
        "contender"
    );
    assert_no_extract_stages(&root);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn corrupt_archive_entry_preserves_existing_destination() {
    let root = test_root("corrupt-entry-preserves-destination");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");

    let archive_path = root.join("corrupt.zip");
    write_single_file_zip(&archive_path, "note.txt", b"replacement");

    let data_start = {
        let file = File::open(&archive_path).expect("open zip archive");
        let mut archive = ZipArchive::new(file).expect("read zip archive");
        let entry = archive.by_index(0).expect("read zip entry");
        entry.data_start()
    };
    let mut archive_file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(&archive_path)
        .expect("open zip archive for corruption");
    archive_file
        .seek(SeekFrom::Start(data_start))
        .expect("seek to zip data");
    let mut first_byte = [0_u8; 1];
    archive_file
        .read_exact(&mut first_byte)
        .expect("read zip data byte");
    first_byte[0] ^= 0xff;
    archive_file
        .seek(SeekFrom::Start(data_start))
        .expect("seek back to zip data");
    archive_file
        .write_all(&first_byte)
        .expect("corrupt zip data");
    archive_file.sync_all().expect("sync corrupt zip archive");

    let destination = root.join("note.txt");
    fs::write(&destination, "original").expect("write existing destination");

    entry_of(&archive_path, "note.txt")
        .extract_to(&destination, true)
        .expect_err("corrupt entry should fail extraction");
    assert_eq!(
        fs::read_to_string(&destination).expect("read preserved destination"),
        "original"
    );
    assert_no_extract_stages(&root);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn rejects_unsupported_tar_entry_kinds_without_replacing_destination() {
    let root = test_root("unsupported-tar-entry-kinds");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");

    let cases = [
        ("symlink", tar::EntryType::symlink()),
        ("hard-link", tar::EntryType::hard_link()),
        ("fifo", tar::EntryType::fifo()),
        ("other", tar::EntryType::new(b'Z')),
    ];

    for (name, entry_type) in cases {
        let archive_path = root.join(format!("{name}.tar"));
        write_single_tar_entry(&archive_path, "entry", entry_type);
        let destination = root.join(format!("{name}.txt"));
        fs::write(&destination, "original").expect("write existing destination");

        let error = entry_of(&archive_path, "entry")
            .extract_to(&destination, true)
            .expect_err("unsupported tar entry should fail extraction");

        assert_eq!(error.kind, ErrorKind::Unsupported);
        assert_eq!(
            fs::read_to_string(&destination).expect("read preserved destination"),
            "original",
            "destination changed for {name} entry"
        );
    }

    assert_no_extract_stages(&root);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn preflights_unsupported_tar_children_before_creating_destination() {
    let root = test_root("unsupported-tar-child-preflight");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");

    let archive_path = root.join("folder.tar");
    write_file_and_fifo_tar(&archive_path, "folder/good.txt", "folder/pipe");

    let destination = root.join("extracted-folder");
    let error = entry_of(&archive_path, "folder")
        .extract_to(&destination, false)
        .expect_err("unsupported child should fail preflight");

    assert_eq!(error.kind, ErrorKind::Unsupported);
    assert!(!destination.exists());
    assert_no_extract_stages(&root);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn unrelated_unsupported_tar_entry_does_not_block_selected_file() {
    let root = test_root("unrelated-unsupported-tar-entry");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");

    let archive_path = root.join("mixed.tar");
    write_file_and_fifo_tar(&archive_path, "selected.txt", "unrelated-pipe");

    let destination = root.join("selected.txt");
    entry_of(&archive_path, "selected.txt")
        .extract_to(&destination, false)
        .expect("extract selected regular entry");

    assert_eq!(
        fs::read_to_string(&destination).expect("read selected extraction"),
        "good"
    );
    assert!(!root.join("unrelated-pipe").exists());
    assert_no_extract_stages(&root);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn materialize_copies_one_entry_into_a_fresh_temp_folder() {
    let root = test_root("materialize");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    let archive_path = root.join("bundle.zip");
    write_zip_entries(
        &archive_path,
        &[("folder/", None), ("folder/report.txt", Some(b"quarterly"))],
    );
    let entry = entry_of(&archive_path, "folder/report.txt");

    let first = entry.materialize().expect("materialize first copy");
    let second = entry.materialize().expect("materialize second copy");

    for copy in [&first, &second] {
        assert_eq!(copy.file_name(), Some(OsStr::new("report.txt")));
        let parent = copy.parent().expect("materialized parent");
        let own = parent.parent().expect("this Phyle's folder");
        assert!(own.parent().unwrap().ends_with("phyle-archive-open"));
        assert_eq!(
            fs::metadata(parent).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(copy).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let own_name = own.file_name().unwrap().to_string_lossy().into_owned();
        let (pid, start) = own_name.split_once('-').expect("named pid-start");
        assert_eq!(pid, std::process::id().to_string());
        assert!(start.parse::<u64>().is_ok(), "{own_name}");
        assert_eq!(
            fs::read_to_string(copy).expect("read materialized copy"),
            "quarterly"
        );
    }
    assert_ne!(first.parent(), second.parent());

    for copy in [&first, &second] {
        let _ = fs::remove_dir_all(copy.parent().expect("materialized parent"));
    }
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn materialize_refuses_folders_missing_entries_and_the_root() {
    let root = test_root("materialize-errors");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    let archive_path = root.join("bundle.zip");
    write_zip_entries(
        &archive_path,
        &[
            ("explicit/", None),
            ("explicit/a.txt", Some(b"a")),
            ("implicit/b.txt", Some(b"b")),
        ],
    );

    let materialize = |inner: &str| {
        entry_of(&archive_path, inner)
            .materialize()
            .expect_err("materialize should fail")
    };

    for folder in ["explicit", "implicit"] {
        let error = materialize(folder);
        assert_eq!(error.kind, ErrorKind::NotAFile, "{folder}");
        assert_eq!(error.message, "Choose a file inside the archive.");
        assert_eq!(
            error.path,
            Some(uri::compose(&archive_path, folder)),
            "{folder}"
        );
    }

    for missing in ["missing.txt", "explicit/missing.txt", ""] {
        let error = materialize(missing);
        assert_eq!(error.kind, ErrorKind::Missing, "{missing:?}");
        assert_eq!(error.message, "The archive entry could not be found.");
    }

    let unsupported = entry_of(&root.join("does-not-exist.rar"), "a.txt")
        .materialize()
        .expect_err("unsupported formats are not found");
    assert_eq!(unsupported.kind, ErrorKind::Missing);

    let missing_archive = entry_of(&root.join("does-not-exist.zip"), "a.txt")
        .materialize()
        .expect_err("a missing archive fails to open");
    assert_eq!(missing_archive.kind, ErrorKind::Io);
    assert!(
        missing_archive
            .message
            .starts_with("Unable to open archive: "),
        "{}",
        missing_archive.message
    );

    let root_error = entry_of(&archive_path, "")
        .extract_to(&root.join("whole"), false)
        .expect_err("the archive root cannot be copied out");
    assert_eq!(root_error.kind, ErrorKind::Unsupported);
    assert_eq!(root_error.path, Some(root_uri(&archive_path)));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn copying_one_zip_entry_out_keeps_its_permission_bits() {
    let root = test_root("zip-entry-permissions");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    let tool = root.join("tool.sh");
    fs::write(&tool, "#!/bin/sh\n").expect("write tool");
    fs::set_permissions(&tool, fs::Permissions::from_mode(0o750)).expect("set tool mode");
    let archive_path = root.join("bundle.zip");
    pack_quietly(
        &[path_string(&tool)],
        &path_string(&archive_path),
        &PackOptions::default(),
    )
    .expect("create archive");

    let copied = root.join("copied.sh");
    entry_of(&archive_path, "tool.sh")
        .extract_to(&copied, false)
        .expect("copy entry out");

    assert_eq!(file_mode(&copied), 0o750);

    let _ = fs::remove_dir_all(&root);
}
