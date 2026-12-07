//! Tests of media content types and URL suffixes.

use super::*;

#[test]
fn url_suffixes_keep_only_short_alphanumeric_extensions() {
    assert_eq!(
        url_suffix(Path::new("/tmp/example.MP4")),
        ".mp4".to_string()
    );
    assert_eq!(url_suffix(Path::new("/tmp/example.bad-ext")), String::new());
}

#[test]
fn content_types_cover_video_audio_and_images_and_default_everything_else() {
    let cases = [
        ("clip.mp4", "video/mp4"),
        ("clip.M4V", "video/mp4"),
        ("clip.mov", "video/quicktime"),
        ("clip.webm", "video/webm"),
        ("clip.ogv", "video/ogg"),
        ("clip.mpeg", "video/mpeg"),
        ("clip.mpg", "video/mpeg"),
        ("clip.3gp", "video/3gpp"),
        ("clip.3g2", "video/3gpp2"),
        ("clip.avi", "video/x-msvideo"),
        ("clip.mkv", "video/x-matroska"),
        ("song.mp3", "audio/mpeg"),
        ("song.m4a", "audio/mp4"),
        ("song.alac", "audio/mp4"),
        ("song.aac", "audio/aac"),
        ("song.wav", "audio/wav"),
        ("song.FLAC", "audio/flac"),
        ("song.oga", "audio/ogg"),
        ("song.ogg", "audio/ogg"),
        ("song.opus", "audio/ogg"),
        ("song.weba", "audio/webm"),
        ("song.aif", "audio/aiff"),
        ("song.aiff", "audio/aiff"),
        ("song.wma", "audio/x-ms-wma"),
        ("photo.png", "image/png"),
        ("photo.JPG", "image/jpeg"),
        ("photo.jpeg", "image/jpeg"),
        ("photo.jfif", "image/jpeg"),
        ("vector.svg", "image/svg+xml"),
        ("anim.gif", "image/gif"),
        ("photo.webp", "image/webp"),
        ("photo.avif", "image/avif"),
        ("anim.apng", "image/apng"),
        ("scan.tif", "image/tiff"),
        ("scan.tiff", "image/tiff"),
        ("photo.heic", "image/heic"),
        ("photo.heif", "image/heif"),
        ("old.bmp", "image/bmp"),
        ("favicon.ico", "image/x-icon"),
        ("pointer.cur", "image/x-icon"),
        ("notes.txt", "application/octet-stream"),
        ("report.pdf", "application/octet-stream"),
        ("Makefile", "application/octet-stream"),
        (".mp4", "application/octet-stream"),
    ];

    for (name, expected) in cases {
        assert_eq!(content_type(Path::new(name)), expected, "{name}");
    }

    assert_eq!(url_suffix(Path::new("/tmp/clip")), "");
    assert_eq!(url_suffix(Path::new("/tmp/clip.")), "");
    assert_eq!(
        url_suffix(Path::new("/tmp/clip.abcdefghijkl")),
        ".abcdefghijkl"
    );
    assert_eq!(url_suffix(Path::new("/tmp/clip.abcdefghijklm")), "");
    assert_eq!(url_suffix(Path::new("/tmp/clip.ünï")), "");
}
