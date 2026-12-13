//! Tests of the media server's registry: dropping the oldest files, releasing
//! remotes, and the URLs it hands out.

use super::super::tests::live_server;
use super::*;

fn file(id: &str, remote: Option<&str>) -> MediaFile {
    let path = PathBuf::from(format!("/tmp/{id}.mp4"));
    match remote {
        Some(remote) => MediaFile::on_disk(remote.to_string(), path),
        None => MediaFile::local(path),
    }
}

fn register(state: &MediaServer, id: &str, remote: Option<&str>) {
    state
        .register(id.to_string(), file(id, remote))
        .expect("register media file");
}

fn registry(state: &MediaServer) -> std::sync::MutexGuard<'_, Registry> {
    state.registry.lock().expect("registry lock")
}

#[test]
fn the_oldest_files_are_dropped_beyond_the_limit() {
    let state = MediaServer::default();
    register(&state, "first", Some("server"));
    for index in 0..MAX_FILES - 1 {
        register(&state, &format!("local{index}"), None);
    }

    assert_eq!(registry(&state).files.len(), MAX_FILES);

    register(&state, "newest", None);
    assert!(!registry(&state).files.contains_key("first"));

    register(&state, "newer", None);
    assert!(!registry(&state).files.contains_key("local0"));

    let registry = registry(&state);
    assert_eq!(registry.files.len(), MAX_FILES);
    assert_eq!(registry.order.len(), MAX_FILES);
    assert_eq!(registry.order.front().map(String::as_str), Some("local1"));
    assert_eq!(registry.order.back().map(String::as_str), Some("newer"));
}

#[test]
fn releasing_a_remote_keeps_other_remotes_and_local_files() {
    let state = MediaServer::default();
    register(&state, "a", Some("alpha"));
    register(&state, "b", Some("beta"));
    register(&state, "c", None);

    assert_eq!(
        state
            .release_remotes(&HashSet::new())
            .expect("release nothing"),
        0
    );
    assert_eq!(
        state
            .release_remotes(&HashSet::from(["alpha".to_string()]))
            .expect("release alpha"),
        1
    );

    let mut ids = registry(&state).files.keys().cloned().collect::<Vec<_>>();
    ids.sort();
    assert_eq!(ids, vec!["b", "c"]);
    assert_eq!(
        registry(&state).order.iter().cloned().collect::<Vec<_>>(),
        vec!["b", "c"]
    );
}

#[test]
fn urls_name_the_server_token_file_id_and_extension() {
    let Some(server) = live_server(b"0123456789abcdef", "MP4") else {
        return;
    };
    let parts = server.preview_path.split('/').collect::<Vec<_>>();

    assert_eq!(parts.len(), 5, "{}", server.preview_path);
    assert_eq!(parts[0], "");
    assert_eq!(parts[1], "media");
    assert_eq!(parts[2], server.token);
    assert_eq!(parts[3].len(), 32);
    assert!(parts[3].chars().all(|ch| ch.is_ascii_alphanumeric()));
    assert_eq!(parts[4], "preview.mp4");
    assert_eq!(server.token.len(), 32);

    let folder_error = server
        .state
        .publish(MediaFile::local(std::env::temp_dir()))
        .expect_err("folders cannot be streamed");
    assert_eq!(folder_error.kind, ErrorKind::NotAFile);
    assert_eq!(
        folder_error.message,
        "Media preview is available for files only."
    );
    let missing_error = server
        .state
        .publish(MediaFile::local(
            std::env::temp_dir().join(format!("missing-{}", paths::nonce(10))),
        ))
        .expect_err("missing files cannot be streamed");
    assert_eq!(missing_error.kind, ErrorKind::Io);
}
