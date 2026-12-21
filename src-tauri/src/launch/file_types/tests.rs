//! Tests for file types and the extension table.

use super::*;

#[test]
fn infers_virtual_file_type_from_extension() {
    let file_type = FileType::of_name("folder/movie.mp4");

    assert_eq!(file_type.key, "mime:video/mp4");
    assert_eq!(file_type.mime_type, "video/mp4");
    assert!(!file_type.label.is_empty());
}

#[test]
fn virtual_file_types_use_the_lowercased_last_extension() {
    let photo = FileType::of_name("Pictures/PHOTO.JPG");
    assert_eq!(photo.key, "mime:image/jpeg");
    assert!(!photo.label.is_empty());
    assert_eq!(photo.mime_type, "image/jpeg");
    assert_eq!(photo.extension.as_deref(), Some("jpg"));

    let tarball = FileType::of_name("backup.gz");
    assert_eq!(tarball.key, format!("mime:{}", tarball.mime_type));
    assert!(tarball.mime_type.contains("gzip"));

    let unknown = FileType::of_name("notes.phyleunknown");
    assert_eq!(unknown.key, "ext:phyleunknown");
    assert_eq!(unknown.label, ".phyleunknown files");
    assert_eq!(unknown.mime_type, "application/octet-stream");
}

#[test]
fn unidentified_extensionless_files_do_not_share_a_default() {
    for path in [".phyleunknown", "phyleunknown"] {
        let file_type = FileType::of_name(path);
        assert!(file_type.key.is_empty(), "{path}");
        assert_eq!(file_type.label, "Unknown file type", "{path}");
        assert_eq!(file_type.mime_type, "application/octet-stream", "{path}");
        assert_eq!(file_type.extension, None, "{path}");
    }
}

#[test]
fn the_extension_table_maps_a_sample_of_extensions() {
    for (extension, mime_type) in [
        ("txt", "text/plain"),
        ("md", "text/markdown"),
        ("csv", "text/csv"),
        ("htm", "text/html"),
        ("css", "text/css"),
        ("mjs", "text/javascript"),
        ("map", "application/json"),
        ("xml", "application/xml"),
        ("pdf", "application/pdf"),
        ("jpeg", "image/jpeg"),
        ("svg", "image/svg+xml"),
        ("avif", "image/avif"),
        ("mp3", "audio/mpeg"),
        ("ogg", "audio/ogg"),
        ("m4v", "video/mp4"),
        ("mov", "video/quicktime"),
        ("mkv", "video/x-matroska"),
        ("7z", "application/x-7z-compressed"),
        ("rar", "application/vnd.rar"),
        ("tar", "application/x-tar"),
        (
            "docx",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ),
        ("xls", "application/vnd.ms-excel"),
        (
            "pptx",
            "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        ),
        ("rs", "text/rust"),
        ("ts", "application/typescript"),
        ("yml", "application/yaml"),
        ("sh", "application/x-shellscript"),
    ] {
        assert_eq!(mime_for(extension), Some(mime_type), "{extension}");
    }

    for extension in ["JPG", "heic", "exe", "tar.gz", ""] {
        assert_eq!(mime_for(extension), None, "{extension}");
    }
}

#[test]
fn equivalent_formats_do_not_depend_on_the_extension() {
    assert_eq!(canonical("video/matroska"), canonical("video/x-matroska"));
    for (first, second) in [("a.jpg", "b.JPEG"), ("a.htm", "b.html")] {
        assert_eq!(
            FileType::of_name(first).mime_type,
            FileType::of_name(second).mime_type
        );
    }
    assert_ne!(
        FileType::of_name("a.jpg").mime_type,
        FileType::of_name("b.png").mime_type
    );
    assert_ne!(
        FileType::of_name("a.csv").mime_type,
        FileType::of_name("b.txt").mime_type
    );
}

#[test]
fn migrate_only_equivalent_preference_keys() {
    for key in ["ext:jpg", "ext:jpeg", "mime:image/jpeg"] {
        assert_eq!(FileType::preference_key(key), "mime:image/jpeg");
    }
    assert_eq!(
        FileType::preference_key("ext:phyleunknown"),
        "ext:phyleunknown"
    );
    assert_eq!(
        FileType::preference_key("mime:video/x-matroska"),
        FileType::of_name("a.mkv").key
    );
}
