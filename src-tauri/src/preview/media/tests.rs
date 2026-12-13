//! Tests of whole-file media previews, and the live-server helpers the
//! server and HTTP tests share.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;

use super::*;
use crate::model::EntryDetails;
use crate::provider::{Listing, Provider, ReadFile};

pub(super) fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("phyle-preview-{label}-{}", paths::nonce(10)));
    fs::create_dir_all(&root).expect("create preview test root");
    root
}

fn path_str(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A started media server serving one file.
pub(super) struct LiveServer {
    pub state: MediaServer,
    pub port: u16,
    pub token: String,
    /// The path part of the file's URL.
    pub preview_path: String,
    /// The temporary file served, for a local one.
    file: Option<PathBuf>,
    /// The remote file served, for a remote one.
    pub fake: Option<Arc<Fake>>,
}

impl Drop for LiveServer {
    fn drop(&mut self) {
        if let Some(file) = &self.file {
            let _ = fs::remove_file(file);
        }
    }
}

/// Serves `contents` as a local file with `extension`, or `None` where the
/// sandbox forbids listening.
pub(super) fn live_server(contents: &[u8], extension: &str) -> Option<LiveServer> {
    let file = std::env::temp_dir().join(format!("phyle-media-{}.{extension}", paths::nonce(10)));
    fs::write(&file, contents).expect("write test media file");
    serve(MediaFile::local(file.clone()), Some(file), None)
}

/// Serves `contents` as a file with `extension` on the remote `fake`, read
/// through its provider.
pub(super) fn live_remote(contents: &[u8], extension: &str) -> Option<LiveServer> {
    live_fake(Fake::new(contents), extension)
}

pub(super) fn live_fake(fake: Fake, extension: &str) -> Option<LiveServer> {
    let fake = Arc::new(fake);
    let at = RemoteRef {
        remote: "fake".to_string(),
        inner: format!("media/movie.{extension}"),
    };
    let size = fake.contents.len() as u64;
    let file = RemoteFile::new(fake.clone(), at, size);
    serve(
        MediaFile::remote("fake".to_string(), file),
        None,
        Some(fake),
    )
}

/// The same `contents` served from a local file and from a remote one.
pub(super) fn local_and_remote(contents: &[u8], extension: &str) -> Vec<LiveServer> {
    [
        live_server(contents, extension),
        live_remote(contents, extension),
    ]
    .into_iter()
    .flatten()
    .collect()
}

fn serve(media: MediaFile, file: Option<PathBuf>, fake: Option<Arc<Fake>>) -> Option<LiveServer> {
    let state = MediaServer::default();
    let url = match state.publish(media) {
        Ok(url) => url,
        Err(error)
            if error.kind == ErrorKind::MediaServer
                && error.message.contains("Operation not permitted") =>
        {
            if let Some(file) = &file {
                let _ = fs::remove_file(file);
            }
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
        fake,
    })
}

/// A remote file held in memory, counting the readers opened and closed.
pub(super) struct Fake {
    pub contents: Bytes,
    pub opened: AtomicUsize,
    pub closed: Arc<AtomicUsize>,
    /// Refuse to open the file.
    pub refuse: bool,
}

impl Fake {
    pub fn new(contents: &[u8]) -> Self {
        Self {
            contents: Bytes::copy_from_slice(contents),
            opened: AtomicUsize::new(0),
            closed: Arc::new(AtomicUsize::new(0)),
            refuse: false,
        }
    }

    pub fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

    pub fn closed(&self) -> usize {
        self.closed.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl remote::Reach for Arc<Fake> {
    async fn provider(&self) -> Result<Arc<dyn Provider>> {
        Ok(self.clone())
    }
}

#[async_trait]
impl Provider for Fake {
    fn uri(&self, inner: &str) -> String {
        format!("remote://fake/{inner}")
    }

    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        Err(self.unsupported("Listing", inner))
    }

    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        Err(self.unsupported("Reading an item's details", inner))
    }

    async fn create_folder(&self, inner: &str) -> Result<()> {
        Err(self.unsupported("Making a folder", inner))
    }

    async fn create_file(&self, inner: &str) -> Result<()> {
        Err(self.unsupported("Making a file", inner))
    }

    async fn rename(&self, from: &str, _to: &str) -> Result<()> {
        Err(self.unsupported("Renaming", from))
    }

    async fn delete(&self, inner: &str) -> Result<()> {
        Err(self.unsupported("Deleting", inner))
    }

    async fn open_read(&self, inner: &str) -> Result<Box<dyn ReadFile>> {
        if self.refuse {
            return Err(
                Error::new(ErrorKind::RemoteUnreachable, "The server went away.")
                    .at(self.uri(inner)),
            );
        }
        self.opened.fetch_add(1, Ordering::SeqCst);
        Ok(Box::new(FakeReader {
            contents: self.contents.clone(),
            closed: self.closed.clone(),
        }))
    }
}

struct FakeReader {
    contents: Bytes,
    closed: Arc<AtomicUsize>,
}

#[async_trait]
impl ReadFile for FakeReader {
    async fn read(&self, range: std::ops::Range<u64>) -> Result<Bytes> {
        let len = self.contents.len();
        let start = (range.start as usize).min(len);
        let end = (range.end as usize).min(len);
        Ok(self.contents.slice(start..end))
    }
}

impl Drop for FakeReader {
    fn drop(&mut self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }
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
fn a_file_on_a_local_folder_remote_is_served_in_place_until_the_remote_goes() {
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
            .map(|file| match &file.source {
                server::Source::Local(path) => Some(path.clone()),
                server::Source::Remote(_) => None,
            }),
        Some(Some(photo.clone())),
        "served from the folder, not through the provider"
    );

    let released = server
        .release_remotes(&std::collections::HashSet::from(["share".to_string()]))
        .expect("release the remote");
    assert_eq!(released, 1);
    assert!(server.registry.lock().expect("registry").get(id).is_none());
    assert!(photo.exists(), "releasing never deletes the file");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_video_on_an_smb_share_streams_through_one_open_handle() {
    use crate::provider::smb::tests::server::{Server, PASSWORD, USER};

    // Its own server: the handles counted are this test's alone.
    let Some(server) = Server::start() else {
        return;
    };
    let folder = server.folder("one", "media");
    let contents = (0..3_000_000_u32)
        .map(|index| (index % 253) as u8)
        .collect::<Vec<_>>();
    fs::write(
        server.share("one").join(&folder).join("clip.mp4"),
        &contents,
    )
    .expect("write the clip");
    let remotes = Remotes::default();
    remotes
        .register(crate::remote::RemoteConfig {
            id: "nas".to_string(),
            name: "NAS".to_string(),
            scheme: "smb".to_string(),
            root: None,
            options: [
                ("endpoint", format!("smb://{}/one", server.address())),
                ("username", USER.to_string()),
                ("password", PASSWORD.to_string()),
            ]
            .into_iter()
            .map(|(key, value)| (key.to_string(), value))
            .collect(),
        })
        .expect("register the remote");
    let media = MediaServer::default();

    let url = tauri::async_runtime::block_on(stream_url(
        &media,
        &remotes,
        format!("remote://nas/{folder}/clip.mp4"),
    ))
    .expect("a stream URL");
    let url = url::Url::parse(&url).expect("parse the URL");
    let port = url.port().expect("a port");
    let get = |range: &str| {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connect");
        stream
            .write_all(
                format!(
                    "GET {} HTTP/1.1\r\nRange: bytes={range}\r\n\r\n",
                    url.path()
                )
                .as_bytes(),
            )
            .expect("send the request");
        let mut response = Vec::new();
        stream
            .read_to_end(&mut response)
            .expect("read the response");
        let split = response
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .expect("a head")
            + 4;
        response.split_off(split)
    };

    assert!(get("0-") == contents, "the whole clip arrives");
    assert!(get("2000000-2099999") == contents[2_000_000..2_100_000]);
    assert!(get("100-199") == contents[100..200]);
    assert_eq!(server.open_files(), 1, "one handle serves every request");

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while server.open_files() > 0 && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    assert_eq!(server.open_files(), 0, "the handle closes once it's left");
}

#[test]
fn a_file_inside_an_archive_is_read_whole_or_copied_out_once_to_stream() {
    let root = temp_root("archive-media");
    let photo = root.join("photo.png");
    fs::write(&photo, b"\x89PNG one").expect("write photo");
    let archive = root.join("pack.zip");
    let pack = || {
        crate::archive::pack(
            &[path_str(&photo)],
            &path_str(&archive),
            true,
            &crate::archive::PackOptions::default(),
            |_| {},
            || false,
        )
        .expect("pack the photo");
    };
    pack();
    let uri = format!("archive://{}!/photo.png", path_str(&archive));
    let remotes = Remotes::default();

    let read = tauri::async_runtime::block_on(bytes(&remotes, uri.clone(), None))
        .expect("read the photo from the archive");
    assert_eq!(read, b"\x89PNG one");

    let server = MediaServer::default();
    let served = |server: &MediaServer| -> Option<PathBuf> {
        let url = match tauri::async_runtime::block_on(stream_url(server, &remotes, uri.clone())) {
            Ok(url) => url,
            Err(error)
                if error.kind == ErrorKind::MediaServer
                    && error.message.contains("Operation not permitted") =>
            {
                return None;
            }
            Err(error) => panic!("create stream URL: {error:?}"),
        };
        let id = url.rsplit('/').nth(1).expect("the URL holds the file's id");
        let registry = server.registry.lock().expect("registry");
        match &registry.get(id).expect("registered").source {
            server::Source::Local(path) => Some(path.clone()),
            server::Source::Remote(_) => panic!("an archive entry is served from a copy"),
        }
    };

    let Some(first) = served(&server) else {
        let _ = fs::remove_dir_all(&root);
        return;
    };
    assert_eq!(fs::read(&first).expect("read the copy"), b"\x89PNG one");
    assert_eq!(served(&server), Some(first.clone()), "the copy is reused");

    // A changed archive gets a new copy. Its size changes, so the stamp
    // does whatever the clock's resolution.
    fs::write(&photo, b"\x89PNG second").expect("change the photo");
    pack();
    let second = served(&server).expect("served again");
    assert_ne!(second, first);
    assert_eq!(fs::read(&second).expect("read the copy"), b"\x89PNG second");

    for copy in [first, second] {
        if let Some(folder) = copy.parent() {
            let _ = fs::remove_dir_all(folder);
        }
    }
    let _ = fs::remove_dir_all(&root);
}
