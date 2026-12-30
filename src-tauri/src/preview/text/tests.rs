//! Tests of local text previews: limits, invalid UTF-8, binary files and
//! errors.

use std::path::{Path, PathBuf};

use super::*;
use crate::paths;

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("phyle-preview-{label}-{}", paths::nonce(10)));
    fs::create_dir_all(&root).expect("create preview test root");
    root
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn text_preview_truncates_at_the_clamped_byte_limit() {
    let root = temp_root("text-limit");
    let small = root.join("small.txt");
    let exact = root.join("exact.txt");
    let large = root.join("large.txt");
    let huge = root.join("huge.txt");
    fs::write(&small, "hello\nworld\n").expect("write small");
    fs::write(&exact, vec![b'a'; 4096]).expect("write exact");
    fs::write(&large, vec![b'b'; 5000]).expect("write large");
    fs::write(&huge, vec![b'c'; 600 * 1024]).expect("write huge");

    let preview = read_local(&path_str(&small), 96 * 1024).expect("small");
    assert_eq!(preview.text, "hello\nworld\n");
    assert!(!preview.truncated);
    assert_eq!(preview.bytes_read, 12);

    let preview = read_local(&path_str(&exact), 10).expect("exact");
    assert!(!preview.truncated, "a 10-byte limit is raised to 4 KiB");
    assert_eq!(preview.bytes_read, 4096);

    let preview = read_local(&path_str(&large), 10).expect("large");
    assert!(preview.truncated);
    assert_eq!(preview.bytes_read, 4096);
    assert_eq!(preview.text, "b".repeat(4096));

    let preview = read_local(&path_str(&large), 4500).expect("large mid");
    assert!(preview.truncated);
    assert_eq!(preview.bytes_read, 4500);

    let preview = read_local(&path_str(&huge), usize::MAX).expect("huge");
    assert!(preview.truncated, "the limit is capped at 512 KiB");
    assert_eq!(preview.bytes_read, 512 * 1024);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn text_preview_replaces_invalid_utf8_including_a_character_cut_at_the_limit() {
    let root = temp_root("text-utf8");
    let cut = root.join("cut.txt");
    let invalid = root.join("invalid.txt");
    let mut cut_bytes = vec![b'a'; 4095];
    cut_bytes.extend_from_slice("é tail".as_bytes());
    fs::write(&cut, &cut_bytes).expect("write cut");
    fs::write(&invalid, [0xff, b'o', b'k']).expect("write invalid");

    let preview = read_local(&path_str(&cut), 4096).expect("cut");
    assert!(preview.truncated);
    assert_eq!(preview.bytes_read, 4096);
    assert_eq!(preview.text, format!("{}\u{FFFD}", "a".repeat(4095)));

    let preview = read_local(&path_str(&invalid), 4096).expect("invalid");
    assert_eq!(preview.text, "\u{FFFD}ok");
    assert_eq!(preview.bytes_read, 3);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn text_preview_flags_a_nul_byte_in_the_first_8_kib_of_the_kept_bytes_as_binary() {
    let root = temp_root("text-binary");
    let early = root.join("early.bin");
    let late = root.join("late.bin");
    let beyond = root.join("beyond.bin");
    fs::write(&early, b"text\0more").expect("write early");
    let mut late_bytes = vec![b'x'; 8192];
    late_bytes.push(0);
    late_bytes.extend_from_slice(b"tail");
    fs::write(&late, &late_bytes).expect("write late");
    let mut beyond_bytes = vec![b'y'; 4096];
    beyond_bytes.push(0);
    fs::write(&beyond, &beyond_bytes).expect("write beyond");

    let error = read_local(&path_str(&early), 4096).expect_err("binary");
    assert_eq!(error.kind, ErrorKind::Binary);
    assert_eq!(error.message, "This file appears to be binary.");
    assert_eq!(error.path, Some(path_str(&early)));

    let preview =
        read_local(&path_str(&late), 96 * 1024).expect("a NUL after 8 KiB is not checked");
    assert_eq!(preview.bytes_read, 8197);
    assert!(preview.text.contains('\0'));

    let preview =
        read_local(&path_str(&beyond), 4096).expect("a NUL past the limit is cut off first");
    assert!(preview.truncated);
    assert_eq!(preview.text, "y".repeat(4096));

    assert!(looks_binary(&[b'a', 0]));
    assert!(!looks_binary(b"plain"));
    assert!(!looks_binary(&[]));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn text_preview_errors_for_missing_files_folders_and_archive_entries() {
    let root = temp_root("text-errors");

    let missing = read_local(&path_str(&root.join("missing.txt")), 4096).expect_err("missing file");
    assert_eq!(missing.kind, ErrorKind::Io);
    assert!(
        missing
            .message
            .starts_with("Unable to read text preview metadata: "),
        "{}",
        missing.message
    );
    assert_eq!(missing.path, Some(path_str(&root.join("missing.txt"))));

    let folder = read_local(&path_str(&root), 4096).expect_err("folder");
    assert_eq!(folder.kind, ErrorKind::NotAFile);
    assert_eq!(folder.message, "Text preview is available for files only.");

    let archive_entry =
        read_local("archive:///tmp/a.zip!/notes.txt", 4096).expect_err("archive entry");
    assert_eq!(archive_entry.kind, ErrorKind::Unsupported);
    assert_eq!(
        archive_entry.message,
        "Fuzzy file search currently supports local folders only."
    );

    let _ = fs::remove_dir_all(&root);
}

/// Packs `files` from `root` into `name` there, in `format`.
fn packed(root: &Path, name: &str, format: crate::archive::PackFormat, files: &[&str]) -> PathBuf {
    let archive = root.join(name);
    let sources = files
        .iter()
        .map(|file| path_str(&root.join(file)))
        .collect::<Vec<_>>();
    crate::archive::pack(
        &sources,
        &path_str(&archive),
        true,
        &crate::archive::PackOptions {
            format,
            ..Default::default()
        },
        |_| {},
        || false,
    )
    .expect("pack the archive");
    archive
}

#[test]
fn text_preview_reads_a_file_inside_a_zip_tar_gz_or_7z_up_to_the_limit() {
    use crate::archive::PackFormat;

    let root = temp_root("text-archive");
    fs::write(root.join("notes.txt"), "hello archive\n").expect("write notes");
    fs::write(root.join("big.txt"), vec![b'b'; 5000]).expect("write big");
    let remotes = Remotes::default();
    let preview = |archive: &Path, inner: &str| {
        tauri::async_runtime::block_on(text(
            &remotes,
            format!("archive://{}!/{inner}", path_str(archive)),
            Some(4096),
        ))
    };

    for (format, name) in [
        (PackFormat::Zip, "bundle.zip"),
        (PackFormat::TarGz, "bundle.tar.gz"),
        (PackFormat::SevenZ, "bundle.7z"),
    ] {
        let archive = packed(&root, name, format, &["notes.txt", "big.txt"]);

        let notes = preview(&archive, "notes.txt").expect("preview notes");
        assert_eq!(notes.text, "hello archive\n", "{name}");
        assert!(!notes.truncated, "{name}");

        let big = preview(&archive, "big.txt").expect("preview big");
        assert_eq!(big.bytes_read, 4096, "{name}");
        assert!(big.truncated, "{name}");

        let missing = preview(&archive, "gone.txt").expect_err("missing entry");
        assert_eq!(missing.kind, ErrorKind::Missing, "{name}");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn file_identity_for_previews_includes_trailing_spaces() {
    let root = crate::backend::scratch::Scratch::new("preview-identity");
    fs::write(root.join("file.txt"), "wrong").unwrap();
    fs::write(root.join("file.txt "), "right").unwrap();
    assert_eq!(
        read_local(&path_str(&root.join("file.txt ")), 1024)
            .unwrap()
            .text,
        "right"
    );
}
