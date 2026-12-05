//! Tests of the media server's registry: dropping the oldest files, releasing
//! remotes, and the URLs it hands out.

use super::super::tests::{live_server, temp_root};
use super::*;

fn file(id: &str, remote: Option<&str>, scratch: Option<PathBuf>) -> MediaFile {
    MediaFile {
        path: PathBuf::from(format!("/tmp/{id}.mp4")),
        remote: remote.map(str::to_string),
        scratch,
    }
}

fn register(state: &MediaServer, id: &str, remote: Option<&str>, scratch: Option<PathBuf>) {
    state
        .register(id.to_string(), file(id, remote, scratch))
        .expect("register media file");
}

fn registry(state: &MediaServer) -> std::sync::MutexGuard<'_, Registry> {
    state.registry.lock().expect("registry lock")
}

#[test]
fn releasing_a_remote_deletes_its_downloaded_files() {
    let root = scratch_base().join(format!("test-{}", paths::nonce(10)));
    let movie = root.join("movie.mp4");
    fs::create_dir_all(&root).expect("create remote media cache root");
    fs::write(&movie, b"media").expect("write cached media");

    let state = MediaServer::default();
    state
        .register(
            "entry".to_string(),
            MediaFile {
                path: movie,
                remote: Some("server".to_string()),
                scratch: Some(root.clone()),
            },
        )
        .expect("register media file");

    let remote_ids = HashSet::from(["server".to_string()]);

    assert_eq!(
        state.release_remotes(&remote_ids).expect("release entries"),
        1
    );
    assert!(!root.exists());
    assert!(registry(&state).files.is_empty());
    assert!(registry(&state).order.is_empty());
}

#[test]
fn the_oldest_files_are_dropped_beyond_the_limit() {
    let remote_root = scratch_base().join(format!("test-prune-{}", paths::nonce(10)));
    fs::create_dir_all(&remote_root).expect("create remote cache root");
    fs::write(remote_root.join("movie.mp4"), b"media").expect("write cached media");
    let outside_root = temp_root("prune-outside");

    let state = MediaServer::default();
    register(&state, "remote", Some("server"), Some(remote_root.clone()));
    register(
        &state,
        "outside",
        Some("server"),
        Some(outside_root.clone()),
    );
    for index in 0..MAX_FILES - 2 {
        register(&state, &format!("local{index}"), None, None);
    }

    assert_eq!(registry(&state).files.len(), MAX_FILES);
    assert!(remote_root.exists());

    register(&state, "newest", None, None);
    assert!(!registry(&state).files.contains_key("remote"));
    assert!(!remote_root.exists(), "a dropped remote copy is deleted");

    register(&state, "newer", None, None);
    assert!(!registry(&state).files.contains_key("outside"));
    assert!(
        outside_root.exists(),
        "folders outside the remote cache are never deleted"
    );

    let registry = registry(&state);
    assert_eq!(registry.files.len(), MAX_FILES);
    assert_eq!(registry.order.len(), MAX_FILES);
    assert_eq!(registry.order.front().map(String::as_str), Some("local0"));
    assert_eq!(registry.order.back().map(String::as_str), Some("newer"));
    drop(registry);

    let _ = fs::remove_dir_all(&outside_root);
}

#[test]
fn releasing_a_remote_keeps_other_remotes_and_local_files() {
    let state = MediaServer::default();
    register(&state, "a", Some("alpha"), None);
    register(&state, "b", Some("beta"), None);
    register(&state, "c", None, None);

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
