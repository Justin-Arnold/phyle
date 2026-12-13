//! Tests of categories and local entry kinds.

use std::fs;

use super::*;
use crate::search::fixtures::temp_root;

#[test]
fn categories_match_the_groups_the_ui_shows() {
    let cases = [
        ("folder", Kind::Directory, Category::Directory),
        ("BACKUP.TAR.GZ", Kind::File, Category::Archive),
        ("photo.JPEG", Kind::File, Category::Image),
        ("clip.mp4", Kind::File, Category::Video),
        ("song.flac", Kind::File, Category::Audio),
        (".gitignore", Kind::File, Category::Config),
        ("main.rs", Kind::File, Category::Code),
        ("budget.xlsx", Kind::File, Category::Spreadsheet),
        ("pitch.pptx", Kind::File, Category::Presentation),
        ("manual.pdf", Kind::File, Category::Document),
        ("payload.bin", Kind::File, Category::File),
    ];

    for (name, kind, expected) in cases {
        assert_eq!(
            Category::of(name, kind),
            expected,
            "unexpected category for {name}"
        );
    }
}

#[test]
fn categories_cover_archives_office_media_and_config_names() {
    let cases = [
        ("photos.zip", Kind::Directory, Category::Directory),
        ("a.zip", Kind::File, Category::Archive),
        ("a.tar", Kind::File, Category::Archive),
        ("a.tar.gz", Kind::File, Category::Archive),
        ("a.tgz", Kind::File, Category::Archive),
        ("a.tar.zst", Kind::File, Category::Archive),
        ("a.tzst", Kind::File, Category::Archive),
        ("a.7z", Kind::File, Category::Archive),
        (".tar", Kind::File, Category::Archive),
        ("a.zip", Kind::Symlink, Category::Archive),
        ("a.tar.bz2", Kind::File, Category::File),
        ("a.tar.xz", Kind::File, Category::File),
        ("a.rar", Kind::File, Category::File),
        ("a.gz", Kind::File, Category::File),
        ("a.pdf", Kind::File, Category::Document),
        ("a.doc", Kind::File, Category::Document),
        ("a.docx", Kind::File, Category::Document),
        ("a.odt", Kind::File, Category::Document),
        ("a.rtf", Kind::File, Category::Document),
        ("a.epub", Kind::File, Category::Document),
        ("a.pages", Kind::File, Category::Document),
        ("a.md", Kind::File, Category::Document),
        ("a.docm", Kind::File, Category::File),
        ("a.xls", Kind::File, Category::Spreadsheet),
        ("a.xlsx", Kind::File, Category::Spreadsheet),
        ("a.ods", Kind::File, Category::Spreadsheet),
        ("a.csv", Kind::File, Category::Spreadsheet),
        ("a.numbers", Kind::File, Category::Spreadsheet),
        ("a.xlsm", Kind::File, Category::File),
        ("a.ppt", Kind::File, Category::Presentation),
        ("a.pptx", Kind::File, Category::Presentation),
        ("a.odp", Kind::File, Category::Presentation),
        ("a.key", Kind::File, Category::Presentation),
        ("a.png", Kind::File, Category::Image),
        ("a.svg", Kind::File, Category::Image),
        ("a.HEIC", Kind::File, Category::Image),
        ("a.webp", Kind::File, Category::Image),
        ("a.mkv", Kind::File, Category::Video),
        ("a.webm", Kind::File, Category::Video),
        ("a.ogv", Kind::File, Category::Video),
        ("a.mp3", Kind::File, Category::Audio),
        ("a.ogg", Kind::File, Category::Audio),
        ("a.opus", Kind::File, Category::Audio),
        ("a.m4a", Kind::File, Category::Audio),
        ("Dockerfile", Kind::File, Category::Config),
        ("Makefile", Kind::File, Category::Config),
        (".env", Kind::File, Category::Config),
        ("app.env", Kind::File, Category::Config),
        ("Cargo.lock", Kind::File, Category::Config),
        ("package.json", Kind::File, Category::Config),
        ("feed.xml", Kind::File, Category::Config),
        (".editorconfig", Kind::File, Category::Config),
        ("index.html", Kind::File, Category::Code),
        ("types.d.ts", Kind::File, Category::Code),
        ("App.svelte", Kind::File, Category::Code),
        ("README", Kind::File, Category::File),
        (".bashrc", Kind::File, Category::File),
        ("file.", Kind::File, Category::File),
        ("image.jpg.txt", Kind::File, Category::Document),
    ];

    for (name, kind, expected) in cases {
        assert_eq!(Category::of(name, kind), expected, "{name} ({kind:?})");
    }
}

#[test]
fn local_kinds_follow_symlinks_only_when_asked() {
    let root = temp_root("kinds");
    fs::write(root.join("file.txt"), "file").expect("file");
    fs::create_dir_all(root.join("folder")).expect("folder");
    std::os::unix::fs::symlink("file.txt", root.join("file-link")).expect("file link");
    std::os::unix::fs::symlink("folder", root.join("folder-link")).expect("folder link");
    std::os::unix::fs::symlink("missing", root.join("broken-link")).expect("broken link");
    let fifo = std::ffi::CString::new(root.join("pipe").to_string_lossy().into_owned())
        .expect("fifo path");
    // SAFETY: the path is a NUL-terminated string that outlives the call.
    assert_eq!(unsafe { libc::mkfifo(fifo.as_ptr(), 0o644) }, 0, "mkfifo");

    let kinds = |name: &str| {
        let path = root.join(name);
        let own = fs::symlink_metadata(&path).expect("symlink metadata");
        let is_symlink = own.file_type().is_symlink();
        let followed = if is_symlink {
            fs::metadata(&path).unwrap_or_else(|_| own.clone())
        } else {
            own.clone()
        };

        (
            Kind::local(&own, is_symlink, false),
            Kind::local(&followed, is_symlink, true),
        )
    };

    assert_eq!(kinds("file.txt"), (Kind::File, Kind::File));
    assert_eq!(kinds("folder"), (Kind::Directory, Kind::Directory));
    assert_eq!(kinds("file-link"), (Kind::Symlink, Kind::File));
    assert_eq!(kinds("folder-link"), (Kind::Symlink, Kind::Directory));
    assert_eq!(kinds("broken-link"), (Kind::Symlink, Kind::Symlink));
    assert_eq!(kinds("pipe"), (Kind::Other, Kind::Other));

    let _ = fs::remove_dir_all(&root);
}
