//! Tests for file types and the extension table.

use super::*;

#[test]
fn infers_virtual_file_type_from_extension() {
    let file_type = FileType::of_name("folder/movie.mp4");

    assert_eq!(file_type.key, "ext:mp4");
    assert_eq!(file_type.mime_type, "video/mp4");
    assert_eq!(file_type.label, ".mp4 files");
}

#[test]
fn virtual_file_types_use_the_lowercased_last_extension() {
    let photo = FileType::of_name("Pictures/PHOTO.JPG");
    assert_eq!(photo.key, "ext:jpg");
    assert_eq!(photo.label, ".jpg files");
    assert_eq!(photo.mime_type, "image/jpeg");
    assert_eq!(photo.extension.as_deref(), Some("jpg"));

    let tarball = FileType::of_name("backup.tar.gz");
    assert_eq!(tarball.key, "ext:gz");
    assert_eq!(tarball.mime_type, "application/gzip");

    let unknown = FileType::of_name("notes.xyz");
    assert_eq!(unknown.key, "ext:xyz");
    assert_eq!(unknown.label, ".xyz files");
    assert_eq!(unknown.mime_type, "application/octet-stream");
}

#[test]
fn virtual_files_without_an_extension_are_keyed_by_mime_type() {
    for path in ["Makefile", ".bashrc", "trailing.", "dir/"] {
        let file_type = FileType::of_name(path);
        assert_eq!(file_type.key, "mime:application/octet-stream", "{path}");
        assert_eq!(file_type.label, "application/octet-stream", "{path}");
        assert_eq!(file_type.mime_type, "application/octet-stream", "{path}");
        assert_eq!(file_type.extension, None, "{path}");
    }
}

#[test]
fn the_extension_table_maps_a_sample_of_extensions() {
    for (extension, mime_type) in [
        ("txt", "text/plain"),
        ("md", "text/plain"),
        ("csv", "text/plain"),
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
        ("rs", "text/plain"),
        ("ts", "text/plain"),
        ("yml", "text/plain"),
        ("sh", "text/plain"),
    ] {
        assert_eq!(mime_for(extension), Some(mime_type), "{extension}");
    }

    for extension in ["JPG", "heic", "exe", "tar.gz", ""] {
        assert_eq!(mime_for(extension), None, "{extension}");
    }
}
