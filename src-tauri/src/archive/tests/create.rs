//! Creating archives in each format, and what comes back out of them.

use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;

use sevenz_rust2::{Archive as SevenZArchive, ArchiveReader as SevenZReader, Password};
use zip::ZipArchive;

use super::*;
use crate::archive::{ArchiveRef, PackFormat};
use crate::error::ErrorKind;

fn with_format(format: PackFormat) -> PackOptions {
    PackOptions {
        format,
        ..PackOptions::default()
    }
}

#[test]
fn archives_and_extracts_selected_items() {
    let root = test_root("round-trip");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("folder")).expect("create test directories");
    fs::write(root.join("note.txt"), "hello").expect("write source file");
    fs::write(root.join("folder").join("nested.txt"), "nested").expect("write nested file");

    let archive_path = root.join("bundle.zip");
    pack_quietly(
        &[
            path_string(&root.join("note.txt")),
            path_string(&root.join("folder")),
        ],
        &path_string(&archive_path),
        &PackOptions::default(),
    )
    .expect("create archive");

    let output_root = root.join("out");
    let extracted = unpack_quietly(&[path_string(&archive_path)], &path_string(&output_root))
        .expect("extract archive");

    let extracted_root = PathBuf::from(&extracted[0]);
    assert_eq!(
        fs::read_to_string(extracted_root.join("note.txt")).expect("read extracted file"),
        "hello"
    );
    assert_eq!(
        fs::read_to_string(extracted_root.join("folder").join("nested.txt"))
            .expect("read nested extracted file"),
        "nested"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn skips_broken_symlinks_inside_archived_folders() {
    let root = test_root("broken-symlink");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("folder")).expect("create test directories");
    fs::write(root.join("folder").join("note.txt"), "hello").expect("write regular file");
    std::os::unix::fs::symlink("missing.txt", root.join("folder").join("broken-link"))
        .expect("create broken symlink");

    let archive_path = root.join("links.zip");
    pack_quietly(
        &[path_string(&root.join("folder"))],
        &path_string(&archive_path),
        &PackOptions::default(),
    )
    .expect("create archive with broken symlink");

    let archive_file = File::open(&archive_path).expect("open archive");
    let mut archive = ZipArchive::new(archive_file).expect("read archive");
    assert!(archive.by_name("folder/").is_ok());
    assert!(archive.by_name("folder/note.txt").is_ok());
    assert!(archive.by_name("folder/broken-link").is_err());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn creates_tar_gz_without_top_level_directory() {
    let root = test_root("tar-gz-flat");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("folder")).expect("create test directory");
    fs::write(root.join("folder").join("nested.txt"), "nested").expect("write nested file");

    let archive_path = root.join("bundle.tar.gz");
    pack_quietly(
        &[path_string(&root.join("folder"))],
        &path_string(&archive_path),
        &PackOptions {
            format: PackFormat::TarGz,
            include_top_level_directory: false,
            ..PackOptions::default()
        },
    )
    .expect("create tar.gz archive");

    let archive_file = File::open(&archive_path).expect("open tar.gz archive");
    let decoder = flate2::read::GzDecoder::new(archive_file);
    let mut archive = tar::Archive::new(decoder);
    let names = archive
        .entries()
        .expect("read tar entries")
        .map(|entry| {
            entry
                .expect("read tar entry")
                .path()
                .expect("read tar entry path")
                .to_string_lossy()
                .into_owned()
        })
        .collect::<Vec<_>>();

    assert!(names.iter().any(|name| name == "nested.txt"));
    assert!(!names.iter().any(|name| name == "folder/nested.txt"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn creates_and_extracts_sevenz_archive() {
    let root = test_root("sevenz-round-trip");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("folder")).expect("create test directories");
    fs::write(root.join("note.txt"), "hello").expect("write source file");
    fs::write(root.join("folder").join("nested.txt"), "nested").expect("write nested file");

    let archive_path = root.join("bundle.7z");
    pack_quietly(
        &[
            path_string(&root.join("note.txt")),
            path_string(&root.join("folder")),
        ],
        &path_string(&archive_path),
        &with_format(PackFormat::SevenZ),
    )
    .expect("create 7z archive");

    let output_root = root.join("out");
    let extracted = unpack_quietly(&[path_string(&archive_path)], &path_string(&output_root))
        .expect("extract 7z archive");

    let extracted_root = PathBuf::from(&extracted[0]);
    assert_eq!(
        fs::read_to_string(extracted_root.join("note.txt")).expect("read extracted file"),
        "hello"
    );
    assert_eq!(
        fs::read_to_string(extracted_root.join("folder").join("nested.txt"))
            .expect("read nested extracted file"),
        "nested"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn creates_password_protected_zip() {
    let root = test_root("zip-password");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    fs::write(root.join("secret.txt"), "classified").expect("write source file");

    let archive_path = root.join("protected.zip");
    pack_quietly(
        &[path_string(&root.join("secret.txt"))],
        &path_string(&archive_path),
        &PackOptions {
            password: Some("open sesame".to_string()),
            ..PackOptions::default()
        },
    )
    .expect("create password zip archive");

    let archive_file = File::open(&archive_path).expect("open protected archive");
    let mut archive = ZipArchive::new(archive_file).expect("read protected archive");
    let mut entry = archive
        .by_name_decrypt("secret.txt", b"open sesame")
        .expect("find encrypted entry")
        .expect("decrypt encrypted entry");
    let mut contents = String::new();
    entry
        .read_to_string(&mut contents)
        .expect("read decrypted entry");

    assert_eq!(contents, "classified");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn creates_password_protected_sevenz() {
    let root = test_root("sevenz-password");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    fs::write(root.join("secret.txt"), "classified").expect("write source file");

    let archive_path = root.join("protected.7z");
    pack_quietly(
        &[path_string(&root.join("secret.txt"))],
        &path_string(&archive_path),
        &PackOptions {
            format: PackFormat::SevenZ,
            password: Some("open sesame".to_string()),
            ..PackOptions::default()
        },
    )
    .expect("create password 7z archive");

    SevenZArchive::open(&archive_path).expect_err("encrypted 7z should require password");
    let archive = SevenZArchive::open_with_password(&archive_path, &Password::from("open sesame"))
        .expect("read encrypted 7z metadata");
    assert!(archive
        .files
        .iter()
        .any(|entry| entry.name() == "secret.txt"));

    let mut reader = SevenZReader::open(&archive_path, Password::from("open sesame"))
        .expect("open encrypted 7z reader");
    let mut contents = String::new();
    reader
        .for_each_entries(|entry, source| {
            if entry.name() == "secret.txt" {
                source
                    .read_to_string(&mut contents)
                    .expect("read encrypted 7z entry");
                return Ok(false);
            }

            Ok(true)
        })
        .expect("extract encrypted 7z entry");

    assert_eq!(contents, "classified");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn short_tar_suffixes_are_browsable_but_cannot_be_chosen_when_creating() {
    let root = test_root("short-suffixes");
    let _ = fs::remove_dir_all(&root);
    let source = write_nested_source(&root);

    let tgz_error = pack_quietly(
        &[path_string(&source)],
        &path_string(&root.join("bundle.tgz")),
        &with_format(PackFormat::TarGz),
    )
    .expect_err("tgz destination is rejected");
    assert_eq!(tgz_error.kind, ErrorKind::InvalidPath);
    assert_eq!(
        tgz_error.message,
        "TAR.GZ archive names must end in .tar.gz."
    );
    assert!(!root.join("bundle.tgz").exists());

    let tzst_error = pack_quietly(
        &[path_string(&source)],
        &path_string(&root.join("bundle.tzst")),
        &with_format(PackFormat::TarZst),
    )
    .expect_err("tzst destination is rejected");
    assert_eq!(tzst_error.kind, ErrorKind::InvalidPath);
    assert_eq!(
        tzst_error.message,
        "TAR.ZST archive names must end in .tar.zst."
    );

    for (format, created, renamed) in [
        (PackFormat::TarGz, "bundle.tar.gz", "bundle.tgz"),
        (PackFormat::TarZst, "bundle.tar.zst", "bundle.tzst"),
    ] {
        pack_quietly(
            &[path_string(&source)],
            &path_string(&root.join(created)),
            &with_format(format),
        )
        .expect("create archive");
        fs::rename(root.join(created), root.join(renamed)).expect("rename archive");

        let entries = ArchiveRef {
            file: root.join(renamed),
            inner: "source".to_string(),
        }
        .list()
        .expect("list renamed archive");
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            vec!["nested", "top.txt"],
            "entries of {renamed}"
        );

        let extracted = unpack_quietly(
            &[path_string(&root.join(renamed))],
            &path_string(&root.join("out")),
        )
        .expect("extract renamed archive");
        assert_eq!(
            extracted,
            vec![path_string(&root.join("out").join("bundle"))]
        );
        assert_eq!(
            fs::read_to_string(
                root.join("out")
                    .join("bundle")
                    .join("source")
                    .join("top.txt")
            )
            .expect("read extracted file"),
            "top level"
        );
        fs::remove_dir_all(root.join("out")).expect("clear output");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_empty_folder_survives_zip_and_tar_round_trips_but_not_sevenz() {
    let root = test_root("empty-folder-round-trip");
    let _ = fs::remove_dir_all(&root);
    let source = root.join("source");
    fs::create_dir_all(source.join("empty")).expect("create empty folder");
    fs::write(source.join("note.txt"), "hello").expect("write note");

    for (format, name, keeps_empty_folder) in [
        (PackFormat::Zip, "bundle.zip", true),
        (PackFormat::Tar, "bundle.tar", true),
        (PackFormat::TarGz, "bundle.tar.gz", true),
        (PackFormat::TarZst, "bundle.tar.zst", true),
        (PackFormat::SevenZ, "bundle.7z", false),
    ] {
        let archive_path = root.join(name);
        pack_quietly(
            &[path_string(&source)],
            &path_string(&archive_path),
            &with_format(format),
        )
        .expect("create archive");

        let listed = ArchiveRef {
            file: archive_path.clone(),
            inner: "source".to_string(),
        }
        .list()
        .expect("list source folder")
        .into_iter()
        .map(|entry| entry.name)
        .collect::<Vec<_>>();
        let expected_listing = if keeps_empty_folder {
            vec!["empty".to_string(), "note.txt".to_string()]
        } else {
            vec!["note.txt".to_string()]
        };
        assert_eq!(listed, expected_listing, "{name}");

        let output = root.join("out");
        let extracted = unpack_quietly(&[path_string(&archive_path)], &path_string(&output))
            .expect("extract archive");
        let extracted_source = PathBuf::from(&extracted[0]).join("source");
        assert!(extracted_source.join("note.txt").is_file(), "{name}");
        assert_eq!(
            extracted_source.join("empty").is_dir(),
            keeps_empty_folder,
            "{name}"
        );
        fs::remove_dir_all(&output).expect("clear output");
    }

    let _ = fs::remove_dir_all(&root);
}
