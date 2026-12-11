//! Listing folders inside archives and reading entries' details.

use std::fs;

use super::*;
use crate::archive::entry::{calendar_seconds, file_mtime};
use crate::archive::{ArchiveRef, PackFormat};
use crate::error::ErrorKind;
use crate::model::EntryKind;

/// Packs `source/folder/nested.txt` and `source/note.txt` into `archive` and
/// checks the root and folder listings, the nested file's details and
/// copying it out.
fn assert_browses_nested_file(label: &str, archive_name: &str, format: PackFormat) -> PathBuf {
    let root = test_root(label);
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("folder")).expect("create test directory");
    fs::write(root.join("folder").join("nested.txt"), "nested").expect("write nested file");
    fs::write(root.join("note.txt"), "hello").expect("write source file");

    let archive_path = root.join(archive_name);
    pack_quietly(
        &[
            path_string(&root.join("folder")),
            path_string(&root.join("note.txt")),
        ],
        &path_string(&archive_path),
        &PackOptions {
            format,
            ..PackOptions::default()
        },
    )
    .expect("create archive");

    let archive_root = ArchiveRef::parse(&root_uri(&archive_path)).expect("parse archive root uri");
    let root_entries = archive_root.list().expect("list archive root");
    let root_names = root_entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.kind))
        .collect::<Vec<_>>();
    assert!(root_names.contains(&("folder", EntryKind::Directory)));
    assert!(root_names.contains(&("note.txt", EntryKind::File)));

    let folder_path = ArchiveRef::parse(
        &root_entries
            .iter()
            .find(|entry| entry.name == "folder")
            .expect("find folder")
            .path,
    )
    .expect("parse folder archive uri");
    let folder_entries = folder_path.list().expect("list folder in archive");
    assert_eq!(folder_entries.len(), 1);
    assert_eq!(folder_entries[0].name, "nested.txt");
    assert_eq!(folder_entries[0].kind, EntryKind::File);

    let nested_path = ArchiveRef::parse(&folder_entries[0].path).expect("parse nested uri");
    let metadata = nested_path.details().expect("stat nested file");
    assert_eq!(metadata.kind, EntryKind::File);
    assert_eq!(metadata.size, Some(6));
    assert!(metadata.is_readonly);

    let copied_path = root.join("copied.txt");
    nested_path
        .extract_to(&copied_path, false)
        .expect("copy entry out");
    assert_eq!(
        fs::read_to_string(copied_path).expect("read copied file"),
        "nested"
    );

    root
}

#[test]
fn browses_zip_archive_and_copies_entries_out() {
    let root = assert_browses_nested_file("zip-browse", "browse.zip", PackFormat::Zip);

    let copied_folder = root.join("copied-folder");
    ArchiveRef {
        file: root.join("browse.zip"),
        inner: "folder".to_string(),
    }
    .extract_to(&copied_folder, false)
    .expect("copy directory out");
    assert_eq!(
        fs::read_to_string(copied_folder.join("nested.txt")).expect("read copied directory entry"),
        "nested"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn browses_sevenz_archive_and_copies_entries_out() {
    let root = assert_browses_nested_file("sevenz-browse", "browse.7z", PackFormat::SevenZ);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn browses_tar_gz_archive_directories() {
    let root = test_root("tar-gz-browse");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("folder")).expect("create test directory");
    fs::write(root.join("folder").join("nested.txt"), "nested").expect("write nested file");

    let archive_path = root.join("browse.tar.gz");
    pack_quietly(
        &[path_string(&root.join("folder"))],
        &path_string(&archive_path),
        &PackOptions {
            format: PackFormat::TarGz,
            ..PackOptions::default()
        },
    )
    .expect("create tar.gz archive");

    let archive_root = ArchiveRef::parse(&root_uri(&archive_path)).expect("parse archive root uri");
    let root_entries = archive_root.list().expect("list tar.gz root");
    let folder = root_entries
        .iter()
        .find(|entry| entry.name == "folder")
        .expect("find folder");
    assert_eq!(folder.kind, EntryKind::Directory);

    let folder_path = ArchiveRef::parse(&folder.path).expect("parse folder uri");
    let folder_entries = folder_path.list().expect("list tar.gz folder");
    assert!(folder_entries
        .iter()
        .any(|entry| entry.name == "nested.txt" && entry.kind == EntryKind::File));

    let _ = fs::remove_dir_all(&root);
}

fn assert_tar_family_round_trip(label: &str, format: PackFormat, archive_name: &str) {
    let root = test_root(label);
    let _ = fs::remove_dir_all(&root);
    let source = write_nested_source(&root);
    let archive_path = root.join(archive_name);

    pack_quietly(
        &[path_string(&source)],
        &path_string(&archive_path),
        &PackOptions {
            format,
            ..PackOptions::default()
        },
    )
    .expect("create archive");

    let archive_root = ArchiveRef::parse(&root_uri(&archive_path)).expect("parse archive root uri");
    let root_entries = archive_root.list().expect("list archive root");
    assert_eq!(
        root_entries
            .iter()
            .map(|entry| (entry.name.as_str(), entry.kind, entry.size))
            .collect::<Vec<_>>(),
        vec![("source", EntryKind::Directory, None)]
    );
    assert_eq!(root_entries[0].path, uri::compose(&archive_path, "source"));

    let nested = ArchiveRef {
        file: archive_path.clone(),
        inner: "source/nested".to_string(),
    };
    let nested_entries = nested.list().expect("list nested folder");
    assert_eq!(
        nested_entries
            .iter()
            .map(|entry| (
                entry.name.clone(),
                entry.path.clone(),
                entry.kind,
                entry.size,
                entry.is_hidden,
                entry.is_symlink,
                entry.is_readonly,
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                "deeper".to_string(),
                uri::compose(&archive_path, "source/nested/deeper"),
                EntryKind::Directory,
                None,
                false,
                false,
                true,
            ),
            (
                "inner.txt".to_string(),
                uri::compose(&archive_path, "source/nested/inner.txt"),
                EntryKind::File,
                Some(14),
                false,
                false,
                true,
            ),
        ]
    );
    assert_eq!(nested_entries[1].modified_at, Some(NESTED_INNER_MTIME));

    let inner = ArchiveRef {
        file: archive_path.clone(),
        inner: "source/nested/inner.txt".to_string(),
    };
    let metadata = inner.details().expect("stat inner entry");
    assert_eq!(
        metadata.path,
        uri::compose(&archive_path, "source/nested/inner.txt")
    );
    assert_eq!(metadata.kind, EntryKind::File);
    assert_eq!(metadata.size, Some(14));
    assert_eq!(metadata.modified_at, Some(NESTED_INNER_MTIME));
    assert_eq!(metadata.created_at, None);
    assert_eq!(metadata.accessed_at, None);
    assert!(!metadata.is_hidden);
    assert!(!metadata.is_symlink);
    assert!(metadata.is_readonly);
    assert!(metadata.permissions.is_none());

    let root_metadata = archive_root.details().expect("stat archive root");
    assert_eq!(root_metadata.path, root_uri(&archive_path));
    assert_eq!(root_metadata.kind, EntryKind::Directory);
    assert_eq!(root_metadata.size, None);
    assert_eq!(root_metadata.modified_at, file_mtime(&archive_path));
    assert!(root_metadata.is_readonly);

    let copied = root.join("copied.txt");
    inner
        .extract_to(&copied, false)
        .expect("copy one entry out");
    assert_eq!(
        fs::read_to_string(&copied).expect("read copied entry"),
        "inner contents"
    );

    let output_root = root.join("out");
    let extracted = unpack_quietly(&[path_string(&archive_path)], &path_string(&output_root))
        .expect("extract whole archive");
    let base_name = PackFormat::stem(&archive_path).expect("archive base name");
    assert_eq!(extracted, vec![path_string(&output_root.join(&base_name))]);
    let extracted_source = output_root.join(&base_name).join("source");
    assert_eq!(
        fs::read_to_string(extracted_source.join("top.txt")).expect("read top"),
        "top level"
    );
    assert_eq!(
        fs::read_to_string(extracted_source.join("nested").join("inner.txt")).expect("read inner"),
        "inner contents"
    );
    assert_eq!(
        fs::read_to_string(
            extracted_source
                .join("nested")
                .join("deeper")
                .join("leaf.txt")
        )
        .expect("read leaf"),
        "leaf"
    );
    assert_eq!(
        file_mode(&extracted_source.join("nested").join("inner.txt")),
        0o640
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_plain_tar_lists_nested_folders_stats_and_extracts_entries() {
    assert_tar_family_round_trip("plain-tar-round-trip", PackFormat::Tar, "bundle.tar");
}

#[test]
fn a_tar_zst_lists_nested_folders_stats_and_extracts_entries() {
    assert_tar_family_round_trip("tar-zst-round-trip", PackFormat::TarZst, "bundle.tar.zst");
}

#[test]
fn tar_bz2_and_tar_xz_are_not_supported_for_browsing_or_extracting() {
    let root = test_root("bz2-xz-unsupported");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");

    for name in ["bundle.tar.bz2", "bundle.tar.xz"] {
        let archive_path = root.join(name);
        fs::write(&archive_path, b"not really compressed").expect("write archive stand-in");

        let browse_error = ArchiveRef {
            file: archive_path.clone(),
            inner: String::new(),
        }
        .list()
        .expect_err("browsing is unsupported");
        assert_eq!(browse_error.kind, ErrorKind::ArchiveFormat);
        assert_eq!(
            browse_error.message,
            "This archive format is not supported for browsing."
        );
        assert_eq!(browse_error.path, Some(path_string(&archive_path)));

        let stat_error = ArchiveRef {
            file: archive_path.clone(),
            inner: "anything".to_string(),
        }
        .details()
        .expect_err("stat is unsupported");
        assert_eq!(stat_error.kind, ErrorKind::ArchiveFormat);

        let output = root.join(format!("out-{name}"));
        let extract_error = unpack_quietly(&[path_string(&archive_path)], &path_string(&output))
            .expect_err("extracting is unsupported");
        assert_eq!(extract_error.kind, ErrorKind::InvalidInput);
        assert_eq!(
            extract_error.message,
            "This archive format is not supported for extraction."
        );
        assert!(
            !output.exists(),
            "nothing is made before every format is checked"
        );
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn zip_entries_written_here_keep_the_files_modified_time() {
    let root = test_root("zip-entry-timestamps");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    let note = root.join("note.txt");
    fs::write(&note, "hello").expect("write note");
    // DOS times hold even seconds only.
    let changed = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    fs::File::options()
        .write(true)
        .open(&note)
        .and_then(|file| file.set_modified(changed))
        .expect("set the note's time");
    let archive_path = root.join("bundle.zip");
    pack_quietly(
        &[path_string(&note)],
        &path_string(&archive_path),
        &PackOptions::default(),
    )
    .expect("create archive");

    let metadata = ArchiveRef {
        file: archive_path,
        inner: "note.txt".to_string(),
    }
    .details()
    .expect("stat zip entry");
    assert_eq!(metadata.modified_at, Some(1_700_000_000));

    assert_eq!(calendar_seconds(1980, 1, 1, 0, 0, 0), Some(315_532_800));
    assert_eq!(
        calendar_seconds(2024, 2, 29, 12, 30, 15),
        Some(1_709_209_815)
    );
    assert_eq!(calendar_seconds(1970, 1, 1, 0, 0, 60), Some(60));
    assert_eq!(calendar_seconds(1969, 12, 31, 23, 59, 59), None);
    assert_eq!(calendar_seconds(2024, 13, 1, 0, 0, 0), None);
    assert_eq!(calendar_seconds(2024, 2, 31, 0, 0, 0), None);
    assert_eq!(calendar_seconds(2023, 2, 29, 0, 0, 0), None);
    assert_eq!(calendar_seconds(2000, 2, 29, 0, 0, 0), Some(951_782_400));
    assert_eq!(calendar_seconds(1900, 2, 29, 0, 0, 0), None);
    assert_eq!(calendar_seconds(2024, 4, 31, 0, 0, 0), None);
    assert_eq!(calendar_seconds(2024, 1, 1, 24, 0, 0), None);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_stopped_listing_gives_up_reading_the_archive() {
    let root = test_root("stopped-listing");
    let _ = fs::remove_dir_all(&root);
    let archive_path = write_two_file_zip(&root);
    let archive_root = ArchiveRef::parse(&root_uri(&archive_path)).expect("parse archive root uri");

    let error = archive_root
        .list_until(&std::sync::atomic::AtomicBool::new(true))
        .expect_err("a stopped listing fails");
    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.message, "The listing was stopped.");

    let listed = archive_root
        .list_until(&std::sync::atomic::AtomicBool::new(false))
        .expect("an unstopped listing reads the archive");
    assert_eq!(listed.len(), 2);

    let _ = fs::remove_dir_all(&root);
}
