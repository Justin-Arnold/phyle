//! Tests for the clipboard: modes, local paths and the text formats.

use super::formats::{local_path, read_gnome_payload, read_uri_list};
use super::*;

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

#[test]
fn parses_gnome_file_clipboard_payload() {
    let parsed = read_gnome_payload("cut\nfile:///tmp/a.txt\nfile:///tmp/b%20c.txt\n")
        .expect("clipboard payload");

    assert_eq!(parsed.mode, Mode::Move);
    assert_eq!(parsed.paths, vec!["/tmp/a.txt", "/tmp/b c.txt"]);
}

#[test]
fn parses_uri_list_ignoring_comments_and_duplicates() {
    let paths =
        read_uri_list("# comment\nfile:///tmp/a.txt\nfile:///tmp/a.txt\nfile:///tmp/b.txt\n");

    assert_eq!(paths, vec!["/tmp/a.txt", "/tmp/b.txt"]);
}

#[test]
fn clipboard_modes_accept_copy_and_move_and_treat_cut_as_move() {
    assert_eq!(Mode::parse("copy").expect("copy"), Mode::Copy);
    assert_eq!(Mode::parse("move").expect("move"), Mode::Move);
    assert_eq!(Mode::parse("cut").expect("cut"), Mode::Move);
}

#[test]
fn other_clipboard_modes_are_rejected_exactly_as_given() {
    for mode in ["Copy", " copy", "link", ""] {
        let error = Mode::parse(mode).expect_err("unsupported mode");
        assert_eq!(error.kind, ErrorKind::InvalidInput);
        assert_eq!(
            error.message,
            format!("Unsupported file clipboard mode: {mode}")
        );
        assert_eq!(error.path, None);
    }
}

#[test]
fn local_clipboard_paths_are_trimmed_and_blank_ones_dropped_keeping_repeats() {
    assert_eq!(
        local_paths(strings(&[" /tmp/a ", "", "   ", "/tmp/b", "/tmp/a"])).expect("normalize"),
        strings(&["/tmp/a", "/tmp/b", "/tmp/a"])
    );
    assert!(local_paths(Vec::new()).expect("normalize empty").is_empty());
}

#[test]
fn remote_and_archive_paths_cannot_go_on_the_system_clipboard() {
    for (path, reported) in [
        (" remote://nas/a.txt ", "remote://nas/a.txt"),
        ("archive:///tmp/a.zip!/b.txt", "archive:///tmp/a.zip!/b.txt"),
    ] {
        let error = local_paths(strings(&["/tmp/ok", path])).expect_err("non-local path");
        assert_eq!(error.kind, ErrorKind::Unsupported);
        assert_eq!(
            error.message,
            "Only local filesystem paths can be written to the system file clipboard."
        );
        assert_eq!(error.path.as_deref(), Some(reported));
    }
}

#[test]
fn a_local_folder_named_with_a_bang_goes_on_the_clipboard() {
    assert_eq!(
        local_paths(strings(&["/tmp/wow!/file.txt"])).expect("a local path"),
        strings(&["/tmp/wow!/file.txt"])
    );
}

#[test]
fn a_remote_path_that_names_no_remote_is_refused() {
    for path in ["remote://", "remote:///a.txt"] {
        let error = local_paths(strings(&[path])).expect_err("malformed remote path");
        assert_eq!(error.kind, ErrorKind::InvalidInput);
        assert_eq!(error.path.as_deref(), Some(path));
    }
}

#[test]
fn file_uris_become_decoded_local_paths() {
    assert_eq!(
        local_path("file:///tmp/a%20b.txt").as_deref(),
        Some("/tmp/a b.txt")
    );
    assert_eq!(
        local_path("file://localhost/tmp/a.txt").as_deref(),
        Some("/tmp/a.txt")
    );
    assert_eq!(local_path("file://server/share/a.txt"), None);
    assert_eq!(local_path("FILE:///tmp/a.txt"), None);
    assert_eq!(local_path("http://example.com/a.txt"), None);
    assert_eq!(local_path("/tmp/a.txt"), None);
}

#[test]
fn uri_lists_skip_blank_lines_and_non_file_uris_and_accept_crlf() {
    assert_eq!(
        read_uri_list(
            "\r\n  file:///tmp/a.txt  \r\nhttp://example.com/x\r\n\r\nfile:///tmp/b.txt\r\n"
        ),
        strings(&["/tmp/a.txt", "/tmp/b.txt"])
    );
    assert!(read_uri_list("").is_empty());
    assert!(read_uri_list("# only a comment\n").is_empty());
}

#[test]
fn gnome_clipboard_payloads_read_copy_and_trimmed_lines() {
    let parsed = read_gnome_payload(
        "\n  copy \n\n file:///tmp/a.txt \nhttp://example.com/x\nfile:///tmp/a.txt\n",
    )
    .expect("clipboard payload");

    assert_eq!(parsed.mode, Mode::Copy);
    assert_eq!(parsed.paths, strings(&["/tmp/a.txt"]));
}

#[test]
fn gnome_clipboard_payloads_need_a_known_action_and_a_file_uri() {
    assert!(read_gnome_payload("").is_none());
    assert!(read_gnome_payload("copy").is_none());
    assert!(read_gnome_payload("copy\n\n").is_none());
    assert!(read_gnome_payload("Copy\nfile:///tmp/a.txt").is_none());
    assert!(read_gnome_payload("link\nfile:///tmp/a.txt").is_none());
    assert!(read_gnome_payload("cut\nhttp://example.com/a.txt").is_none());
}

#[test]
fn a_file_clipboard_payload_with_a_header_line_is_read() {
    let read = read_gnome_payload("x-special/nautilus-clipboard\ncut\nfile:///tmp/a.txt\n")
        .expect("a payload with its header");
    assert_eq!(read.mode, Mode::Move);
    assert_eq!(read.paths, strings(&["/tmp/a.txt"]));
    assert!(read_gnome_payload("x-special/nautilus-clipboard\n").is_none());
}

#[test]
fn files_are_written_as_a_uri_list_and_a_gnome_payload() {
    let paths = strings(&["/tmp/a b.txt", "/tmp/c.txt"]);

    assert_eq!(
        formats::uri_list(&paths).expect("uri list"),
        "file:///tmp/a%20b.txt\nfile:///tmp/c.txt"
    );
    assert_eq!(
        formats::gnome_payload(Mode::Move, &paths).expect("payload"),
        "cut\nfile:///tmp/a%20b.txt\nfile:///tmp/c.txt"
    );
    assert_eq!(
        formats::gnome_payload(Mode::Copy, &paths[1..]).expect("payload"),
        "copy\nfile:///tmp/c.txt"
    );

    let error = formats::uri_list(&strings(&["relative.txt"])).expect_err("relative path");
    assert_eq!(error.kind, ErrorKind::InvalidPath);
    assert_eq!(error.message, "Unable to convert path to a file URI.");
    assert_eq!(error.path.as_deref(), Some("relative.txt"));
}

#[test]
fn found_files_serialize_their_mode_in_lowercase() {
    let value = serde_json::to_value(ClipboardFiles {
        mode: Mode::Move,
        paths: strings(&["/tmp/a.txt"]),
    })
    .expect("serializes");

    assert_eq!(
        value,
        serde_json::json!({ "mode": "move", "paths": ["/tmp/a.txt"] })
    );
}

#[test]
fn file_identity_survives_percent_decoding() {
    assert_eq!(local_path("file:///tmp/%FF.txt"), None);
    assert_eq!(
        local_path("file:///tmp/%EF%BF%BD.txt").as_deref(),
        Some("/tmp/�.txt")
    );
}

#[test]
fn file_identity_survives_a_clipboard_round_trip() {
    let paths = strings(&["/tmp/note ", "/tmp/note"]);
    let payload = formats::uri_list(&local_paths(paths.clone()).unwrap()).unwrap();
    assert_eq!(read_uri_list(&payload), paths);
}
