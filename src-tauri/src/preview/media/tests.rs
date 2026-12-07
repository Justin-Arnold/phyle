//! Tests of whole-file media previews, and the live-server helpers the
//! server and HTTP tests share.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};

use super::*;

pub(super) fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("phyle-preview-{label}-{}", paths::nonce(10)));
    fs::create_dir_all(&root).expect("create preview test root");
    root
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A started media server serving one temporary file.
pub(super) struct LiveServer {
    pub state: MediaServer,
    pub port: u16,
    pub token: String,
    /// The path part of the file's URL.
    pub preview_path: String,
    file: PathBuf,
}

impl Drop for LiveServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
    }
}

/// Serves `contents` as a file with `extension`, or `None` where the sandbox
/// forbids listening.
pub(super) fn live_server(contents: &[u8], extension: &str) -> Option<LiveServer> {
    let file = std::env::temp_dir().join(format!("phyle-media-{}.{extension}", paths::nonce(10)));
    fs::write(&file, contents).expect("write test media file");
    let state = MediaServer::default();
    let url = match state.publish(MediaFile::local(file.clone())) {
        Ok(url) => url,
        Err(error)
            if error.kind == ErrorKind::MediaServer
                && error.message.contains("Operation not permitted") =>
        {
            let _ = fs::remove_file(&file);
            return None;
        }
        Err(error) => panic!("create stream URL: {error:?}"),
    };
    let parsed = url::Url::parse(&url).expect("parse stream URL");
    let token = state
        .endpoint
        .lock()
        .expect("endpoint lock")
        .as_ref()
        .expect("server started")
        .token
        .clone();

    Some(LiveServer {
        state,
        port: parsed.port().expect("stream URL includes port"),
        token,
        preview_path: parsed.path().to_string(),
        file,
    })
}

/// Sends `request`, closes the writing side and returns the whole response.
pub(super) fn exchange(port: u16, request: &str) -> String {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect to stream server");
    stream
        .write_all(request.as_bytes())
        .expect("write stream request");
    stream
        .shutdown(std::net::Shutdown::Write)
        .expect("finish stream request");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("read stream response");
    String::from_utf8_lossy(&response).into_owned()
}

#[test]
fn media_preview_reads_whole_files_up_to_a_clamped_limit() {
    let root = temp_root("media-limit");
    let small = root.join("small.mp3");
    let mebibyte = root.join("exact.mp3");
    let over = root.join("over.mp3");
    fs::write(&small, b"ID3 data").expect("write small");
    fs::write(&mebibyte, vec![1_u8; 1024 * 1024]).expect("write exact");
    fs::write(&over, vec![1_u8; 1024 * 1024 + 1]).expect("write over");

    assert_eq!(
        read_whole(&path_str(&small), 0).expect("small"),
        b"ID3 data"
    );
    assert_eq!(
        read_whole(&path_str(&mebibyte), 0)
            .expect("a zero limit is raised to 1 MiB")
            .len(),
        1024 * 1024
    );
    let error = read_whole(&path_str(&over), 0).expect_err("too large");
    assert_eq!(error.kind, ErrorKind::TooLarge);
    assert_eq!(
        error.message,
        "This media file is too large for inline preview."
    );
    assert_eq!(
        read_whole(&path_str(&over), 2 * 1024 * 1024)
            .expect("a larger limit allows it")
            .len(),
        1024 * 1024 + 1
    );

    let folder = read_whole(&path_str(&root), 0).expect_err("folder");
    assert_eq!(folder.kind, ErrorKind::NotAFile);
    assert_eq!(folder.message, "Media preview is available for files only.");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_file_on_a_mounted_remote_is_served_in_place_until_the_remote_goes() {
    let root = temp_root("mounted-remote");
    let photo = root.join("photo.png");
    fs::write(&photo, b"\x89PNG").expect("write photo");
    let remotes = Remotes::default();
    remotes
        .register(crate::remote::RemoteConfig {
            id: "share".to_string(),
            name: "Share".to_string(),
            scheme: "fs".to_string(),
            root: Some(path_str(&root)),
            options: Default::default(),
        })
        .expect("register the remote");
    let server = MediaServer::default();

    let url = match tauri::async_runtime::block_on(stream_url(
        &server,
        &remotes,
        "remote://share/photo.png".to_string(),
    )) {
        Ok(url) => url,
        Err(error)
            if error.kind == ErrorKind::MediaServer
                && error.message.contains("Operation not permitted") =>
        {
            let _ = fs::remove_dir_all(&root);
            return;
        }
        Err(error) => panic!("create stream URL: {error:?}"),
    };
    let id = url.rsplit('/').nth(1).expect("the URL holds the file's id");
    assert_eq!(
        server
            .registry
            .lock()
            .expect("registry")
            .get(id)
            .map(|file| file.path.clone()),
        Some(photo.clone()),
        "served from the mount, not from a download"
    );

    let released = server
        .release_remotes(&std::collections::HashSet::from(["share".to_string()]))
        .expect("release the remote");
    assert_eq!(released, 1);
    assert!(server.registry.lock().expect("registry").get(id).is_none());
    assert!(
        photo.exists(),
        "releasing never deletes a file on the mount"
    );

    let _ = fs::remove_dir_all(&root);
}
