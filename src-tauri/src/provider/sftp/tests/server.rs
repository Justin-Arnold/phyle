//! An SFTP server for tests: russh's SSH server with an SFTP handler that
//! serves a scratch folder as `/`, on a loopback port. It records each login
//! attempt, counts open handles, and can drop its connections.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use russh::keys::PublicKey;
use russh::server::{self, Auth, ChannelOpenHandle, Msg, Response, Session};
use russh::{Channel, ChannelId, Disconnect};
use russh_sftp::protocol::{
    Attrs, Data, ExtendedReply, File, FileAttributes, Handle, Name, OpenFlags, Packet, SftpHandle,
    Status, StatusCode, Version,
};
use russh_sftp::server::StatusReply;
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

use super::keys;
use crate::backend::scratch::Scratch;
use crate::provider::sftp::known_hosts::fingerprint;

/// The login folder every test user has.
pub const HOME: &str = "/home/tester";

/// The user every test logs in as.
pub const USER: &str = "tester";

/// What the server lets in, and how it behaves.
#[derive(Clone)]
pub struct Options {
    /// A password taken by the `password` method.
    pub password: Option<String>,
    /// A password taken only by `keyboard-interactive`.
    pub interactive_password: Option<String>,
    /// Keys taken by the `publickey` method.
    pub keys: Vec<PublicKey>,
    /// Whether the server has `posix-rename@openssh.com`.
    pub posix_rename: bool,
    /// How many names one `readdir` gives.
    pub batch: usize,
    /// The seed of the server's own key.
    pub host_seed: u8,
    /// Codes asked for by `keyboard-interactive` after a password or key is
    /// taken, one a round, as a second factor.
    pub codes: Vec<String>,
    /// Whether it forwards `direct-tcpip` channels, as a jump host does.
    pub forwards: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            password: Some("hunter2".to_string()),
            interactive_password: None,
            keys: Vec::new(),
            posix_rename: true,
            batch: 100,
            host_seed: 200,
            codes: Vec::new(),
            forwards: false,
        }
    }
}

struct Shared {
    options: Options,
    /// The real folder served as `/`.
    root: PathBuf,
    /// Each login attempt: `password`, `interactive`, `offered <fp>` or
    /// `publickey <fp>`.
    log: Mutex<Vec<String>>,
    connections: AtomicUsize,
    open_handles: AtomicUsize,
    sessions: Mutex<Vec<server::Handle>>,
    /// Each connection's task.
    running: Mutex<Vec<JoinHandle<()>>>,
}

/// A running test server. It stops when dropped.
pub struct Server {
    pub port: u16,
    pub host_key: PublicKey,
    /// Kept so the folder lives as long as the server.
    _folder: Scratch,
    shared: Arc<Shared>,
    listening: JoinHandle<()>,
}

impl Server {
    pub async fn start(options: Options) -> Self {
        let folder = Scratch::new("sftp-server");
        let root = fs::canonicalize(&*folder).unwrap();
        fs::create_dir_all(root.join(HOME.trim_start_matches('/'))).unwrap();

        let host = keys::user(options.host_seed);
        let host_key = host.public_key().clone();
        let config = Arc::new(server::Config {
            keys: vec![host],
            auth_rejection_time: Duration::ZERO,
            auth_rejection_time_initial: Some(Duration::ZERO),
            inactivity_timeout: None,
            ..Default::default()
        });

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let shared = Arc::new(Shared {
            options,
            root,
            log: Mutex::new(Vec::new()),
            connections: AtomicUsize::new(0),
            open_handles: AtomicUsize::new(0),
            sessions: Mutex::new(Vec::new()),
            running: Mutex::new(Vec::new()),
        });

        let accepting = shared.clone();
        let listening = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                accepting.connections.fetch_add(1, Ordering::SeqCst);
                let handler = SshSession {
                    shared: accepting.clone(),
                    channels: HashMap::new(),
                    first_factor: false,
                    round: 0,
                };
                let config = config.clone();
                let sessions = accepting.clone();
                let running = tokio::spawn(async move {
                    if let Ok((handle, session)) =
                        server::start_stream(config, stream, handler).await
                    {
                        sessions.sessions.lock().unwrap().push(handle);
                        // Dropping the session, as `hang_up` does, closes the socket.
                        let _ = session.await;
                    }
                });
                accepting.running.lock().unwrap().push(running);
            }
        });

        Self {
            port,
            host_key,
            _folder: folder,
            shared,
            listening,
        }
    }

    /// The real path of `path` on the server.
    pub fn real(&self, path: &str) -> PathBuf {
        self.shared.root.join(path.trim_start_matches('/'))
    }

    /// The login attempts so far.
    pub fn log(&self) -> Vec<String> {
        self.shared.log.lock().unwrap().clone()
    }

    pub fn connections(&self) -> usize {
        self.shared.connections.load(Ordering::SeqCst)
    }

    /// Files and folders open on the server right now.
    pub fn open_handles(&self) -> usize {
        self.shared.open_handles.load(Ordering::SeqCst)
    }

    /// Closes every connection's socket without a word, as a server that
    /// stopped waiting for a login does.
    pub fn hang_up(&self) {
        for running in self.shared.running.lock().unwrap().drain(..) {
            running.abort();
        }
    }

    /// Ends every connection, as a server restart would.
    pub async fn drop_connections(&self) {
        let sessions: Vec<_> = self.shared.sessions.lock().unwrap().drain(..).collect();
        for session in sessions {
            let _ = session
                .disconnect(
                    Disconnect::ByApplication,
                    "restarting".to_string(),
                    String::new(),
                )
                .await;
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.listening.abort();
    }
}

struct SshSession {
    shared: Arc<Shared>,
    channels: HashMap<ChannelId, Channel<Msg>>,
    /// Whether a password or key was taken, and codes are asked next.
    first_factor: bool,
    /// Which code is asked next.
    round: usize,
}

impl SshSession {
    fn note(&self, line: String) {
        self.shared.log.lock().unwrap().push(line);
    }

    /// Accepts a first factor, or takes it in part when codes come next.
    fn first_taken(&mut self) -> Auth {
        if self.shared.options.codes.is_empty() {
            return Auth::Accept;
        }
        self.first_factor = true;
        Auth::Reject {
            proceed_with_methods: Some(russh::MethodSet::from(
                &[russh::MethodKind::KeyboardInteractive][..],
            )),
            partial_success: true,
        }
    }

    /// The question for the code `round`.
    fn code_round(&self) -> Auth {
        Auth::Partial {
            name: "".into(),
            instructions: if self.round == 0 {
                "Open your authenticator.".into()
            } else {
                "".into()
            },
            prompts: vec![(format!("Code {}: ", self.round + 1).into(), false)].into(),
        }
    }

    fn takes(&self, key: &PublicKey) -> bool {
        self.shared
            .options
            .keys
            .iter()
            .any(|taken| taken.key_data() == key.key_data())
    }
}

impl server::Handler for SshSession {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        self.note("password".to_string());
        let taken = self.shared.options.password.as_deref() == Some(password);
        Ok(if user == USER && taken {
            self.first_taken()
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey_offered(
        &mut self,
        user: &str,
        offer: server::PublicKeyOffer<'_>,
    ) -> Result<Auth, Self::Error> {
        self.note(format!("offered {}", fingerprint(offer.public_key)));
        Ok(if user == USER && self.takes(offer.public_key) {
            Auth::Accept
        } else {
            Auth::reject()
        })
    }

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: server::VerifiedPublicKey<'_>,
    ) -> Result<Auth, Self::Error> {
        self.note(format!("publickey {}", fingerprint(key.public_key)));
        Ok(if user == USER && self.takes(key.public_key) {
            self.first_taken()
        } else {
            Auth::reject()
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        user: &str,
        _submethods: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        if self.first_factor {
            let codes = &self.shared.options.codes;
            return Ok(match response {
                None => {
                    self.note("code".to_string());
                    self.round = 0;
                    self.code_round()
                }
                Some(mut response) => {
                    let answer = response.next().unwrap_or_default();
                    if answer.as_ref() != codes[self.round].as_bytes() {
                        Auth::reject()
                    } else if self.round + 1 < codes.len() {
                        self.round += 1;
                        self.code_round()
                    } else {
                        Auth::Accept
                    }
                }
            });
        }
        let Some(password) = self.shared.options.interactive_password.clone() else {
            return Ok(Auth::reject());
        };
        match response {
            None => {
                self.note("interactive".to_string());
                Ok(Auth::Partial {
                    name: "".into(),
                    instructions: "".into(),
                    prompts: vec![("Password: ".into(), false)].into(),
                })
            }
            Some(mut response) => {
                let answer = response.next().unwrap_or_default();
                Ok(if user == USER && answer.as_ref() == password.as_bytes() {
                    self.first_taken()
                } else {
                    Auth::reject()
                })
            }
        }
    }

    async fn channel_open_direct_tcpip(
        &mut self,
        channel: Channel<Msg>,
        host_to_connect: &str,
        port_to_connect: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        let Ok(port) = u16::try_from(port_to_connect) else {
            return Ok(());
        };
        if !self.shared.options.forwards {
            return Ok(());
        }
        let Ok(mut onward) = tokio::net::TcpStream::connect((host_to_connect, port)).await else {
            return Ok(());
        };
        self.shared
            .log
            .lock()
            .unwrap()
            .push(format!("forward {host_to_connect}:{port}"));
        reply.accept().await;
        tokio::spawn(async move {
            let mut stream = channel.into_stream();
            let _ = tokio::io::copy_bidirectional(&mut stream, &mut onward).await;
        });
        Ok(())
    }

    async fn channel_open_session(
        &mut self,
        channel: Channel<Msg>,
        reply: ChannelOpenHandle,
        _session: &mut Session,
    ) -> Result<(), Self::Error> {
        self.channels.insert(channel.id(), channel);
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(
        &mut self,
        id: ChannelId,
        name: &str,
        session: &mut Session,
    ) -> Result<(), Self::Error> {
        match (name, self.channels.remove(&id)) {
            ("sftp", Some(channel)) => {
                session.channel_success(id)?;
                let folder = Folder {
                    shared: self.shared.clone(),
                    open: HashMap::new(),
                    next: 0,
                };
                russh_sftp::server::run(channel.into_stream(), folder).await;
            }
            _ => session.channel_failure(id)?,
        }
        Ok(())
    }
}

enum Open {
    File(fs::File),
    Folder(VecDeque<File>),
}

/// The SFTP side: the scratch folder, as a server would show it.
struct Folder {
    shared: Arc<Shared>,
    open: HashMap<Vec<u8>, Open>,
    next: u64,
}

fn ok(id: u32) -> Status {
    Status {
        id,
        status_code: StatusCode::Ok,
        error_message: "Ok".to_string(),
        language_tag: "en-US".to_string(),
    }
}

fn failed(error: io::Error) -> StatusReply {
    let code = match error.kind() {
        io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    };
    code.with_message(error.to_string())
}

/// Two SSH strings, as `posix-rename@openssh.com` sends its paths.
fn two_strings(data: &[u8]) -> Option<(String, String)> {
    let mut rest = data;
    let mut take = || {
        let len = u32::from_be_bytes(rest.get(..4)?.try_into().ok()?) as usize;
        let text = String::from_utf8(rest.get(4..4 + len)?.to_vec()).ok()?;
        rest = &rest[4 + len..];
        Some(text)
    };
    Some((take()?, take()?))
}

impl Folder {
    /// The server path `path` as an absolute, tidy path.
    fn absolute(path: &str) -> String {
        let joined = if path.starts_with('/') {
            PathBuf::from(path)
        } else {
            Path::new(HOME).join(path)
        };
        let mut parts: Vec<String> = Vec::new();
        for part in joined.components() {
            match part {
                Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
                Component::ParentDir => {
                    parts.pop();
                }
                _ => {}
            }
        }
        format!("/{}", parts.join("/"))
    }

    fn real(&self, path: &str) -> PathBuf {
        self.shared
            .root
            .join(Self::absolute(path).trim_start_matches('/'))
    }

    fn hold(&mut self, open: Open) -> SftpHandle {
        self.next += 1;
        let handle = format!("h{}", self.next).into_bytes();
        self.open.insert(handle.clone(), open);
        self.shared.open_handles.fetch_add(1, Ordering::SeqCst);
        SftpHandle::from(handle)
    }

    fn file(&self, handle: &SftpHandle) -> Result<&fs::File, StatusReply> {
        match self.open.get(handle.as_bytes()) {
            Some(Open::File(file)) => Ok(file),
            _ => Err(StatusCode::Failure.with_message("not an open file")),
        }
    }
}

impl russh_sftp::server::Handler for Folder {
    type Error = StatusReply;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported.into()
    }

    async fn init(
        &mut self,
        _version: u32,
        _extensions: HashMap<String, String>,
    ) -> Result<Version, Self::Error> {
        let mut version = Version::new();
        version
            .extensions
            .insert("limits@openssh.com".to_string(), "1".to_string());
        if self.shared.options.posix_rename {
            version
                .extensions
                .insert("posix-rename@openssh.com".to_string(), "1".to_string());
        }
        Ok(version)
    }

    async fn open(
        &mut self,
        id: u32,
        filename: String,
        pflags: OpenFlags,
        _attrs: FileAttributes,
    ) -> Result<Handle, Self::Error> {
        let mut options = OpenOptions::new();
        options
            .read(pflags.contains(OpenFlags::READ))
            .write(pflags.contains(OpenFlags::WRITE))
            .append(pflags.contains(OpenFlags::APPEND));
        if pflags.contains(OpenFlags::EXCLUDE) {
            options.create_new(true);
        } else if pflags.contains(OpenFlags::CREATE) {
            options.create(true);
        }
        if pflags.contains(OpenFlags::TRUNCATE) {
            options.truncate(true);
        }
        let file = options.open(self.real(&filename)).map_err(failed)?;
        Ok(Handle {
            id,
            handle: self.hold(Open::File(file)),
        })
    }

    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        if self.open.remove(handle.as_bytes()).is_some() {
            self.shared.open_handles.fetch_sub(1, Ordering::SeqCst);
        }
        Ok(ok(id))
    }

    async fn read(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        len: u32,
    ) -> Result<Data, Self::Error> {
        let file = self.file(&handle)?;
        let mut data = vec![0; len as usize];
        let mut got = 0;
        while got < data.len() {
            match file.read_at(&mut data[got..], offset + got as u64) {
                Ok(0) => break,
                Ok(read) => got += read,
                Err(error) => return Err(failed(error)),
            }
        }
        if got == 0 {
            return Err(StatusCode::Eof.into());
        }
        data.truncate(got);
        Ok(Data { id, data })
    }

    async fn write(
        &mut self,
        id: u32,
        handle: SftpHandle,
        offset: u64,
        data: Vec<u8>,
    ) -> Result<Status, Self::Error> {
        self.file(&handle)?
            .write_all_at(&data, offset)
            .map_err(failed)?;
        Ok(ok(id))
    }

    async fn lstat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let metadata = fs::symlink_metadata(self.real(&path)).map_err(failed)?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn stat(&mut self, id: u32, path: String) -> Result<Attrs, Self::Error> {
        let metadata = fs::metadata(self.real(&path)).map_err(failed)?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        let metadata = self.file(&handle)?.metadata().map_err(failed)?;
        Ok(Attrs {
            id,
            attrs: FileAttributes::from(&metadata),
        })
    }

    async fn setstat(
        &mut self,
        id: u32,
        path: String,
        attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        if let Some(mode) = attrs.permissions {
            fs::set_permissions(self.real(&path), fs::Permissions::from_mode(mode & 0o7777))
                .map_err(failed)?;
        }
        if let (Some(atime), Some(mtime)) = (attrs.atime, attrs.mtime) {
            let at = |seconds: u32| UNIX_EPOCH + Duration::from_secs(u64::from(seconds));
            let times = fs::FileTimes::new()
                .set_accessed(at(atime))
                .set_modified(at(mtime));
            OpenOptions::new()
                .write(true)
                .open(self.real(&path))
                .and_then(|file| file.set_times(times))
                .map_err(failed)?;
        }
        Ok(ok(id))
    }

    async fn opendir(&mut self, id: u32, path: String) -> Result<Handle, Self::Error> {
        let real = self.real(&path);
        let mut names = VecDeque::new();
        for entry in fs::read_dir(&real).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            let metadata = fs::symlink_metadata(entry.path()).map_err(failed)?;
            names.push_back(File::new(
                entry.file_name().to_string_lossy().into_owned(),
                FileAttributes::from(&metadata),
            ));
        }
        names.push_front(File::new(
            ".",
            FileAttributes::from(&fs::metadata(&real).map_err(failed)?),
        ));
        Ok(Handle {
            id,
            handle: self.hold(Open::Folder(names)),
        })
    }

    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        let batch = self.shared.options.batch;
        match self.open.get_mut(handle.as_bytes()) {
            Some(Open::Folder(names)) if names.is_empty() => Err(StatusCode::Eof.into()),
            Some(Open::Folder(names)) => {
                let take = batch.min(names.len());
                Ok(Name {
                    id,
                    files: names.drain(..take).collect(),
                })
            }
            _ => Err(StatusCode::Failure.with_message("not an open folder")),
        }
    }

    async fn remove(&mut self, id: u32, filename: String) -> Result<Status, Self::Error> {
        fs::remove_file(self.real(&filename)).map_err(failed)?;
        Ok(ok(id))
    }

    async fn mkdir(
        &mut self,
        id: u32,
        path: String,
        _attrs: FileAttributes,
    ) -> Result<Status, Self::Error> {
        fs::create_dir(self.real(&path)).map_err(failed)?;
        Ok(ok(id))
    }

    async fn rmdir(&mut self, id: u32, path: String) -> Result<Status, Self::Error> {
        fs::remove_dir(self.real(&path)).map_err(failed)?;
        Ok(ok(id))
    }

    async fn realpath(&mut self, id: u32, path: String) -> Result<Name, Self::Error> {
        let real = fs::canonicalize(self.real(&path)).map_err(failed)?;
        let inside = real
            .strip_prefix(&self.shared.root)
            .map_err(|_| StatusCode::NoSuchFile.with_message("outside the server"))?;
        let shown = format!("/{}", inside.to_string_lossy());
        Ok(Name {
            id,
            files: vec![File::dummy(shown)],
        })
    }

    async fn rename(
        &mut self,
        id: u32,
        oldpath: String,
        newpath: String,
    ) -> Result<Status, Self::Error> {
        // SFTP's own rename never replaces anything.
        let target = self.real(&newpath);
        if fs::symlink_metadata(&target).is_ok() {
            return Err(StatusCode::Failure.with_message("the target exists"));
        }
        fs::rename(self.real(&oldpath), target).map_err(failed)?;
        Ok(ok(id))
    }

    async fn extended(
        &mut self,
        id: u32,
        request: String,
        data: Vec<u8>,
    ) -> Result<Packet, Self::Error> {
        match request.as_str() {
            "limits@openssh.com" => {
                let mut data = Vec::new();
                for limit in [256 * 1024u64, 255 * 1024, 255 * 1024, 0] {
                    data.extend_from_slice(&limit.to_be_bytes());
                }
                Ok(Packet::ExtendedReply(ExtendedReply { id, data }))
            }
            "posix-rename@openssh.com" if self.shared.options.posix_rename => {
                let (from, to) = two_strings(&data)
                    .ok_or_else(|| StatusCode::BadMessage.with_message("bad paths"))?;
                fs::rename(self.real(&from), self.real(&to)).map_err(failed)?;
                Ok(Packet::Status(ok(id)))
            }
            _ => Err(StatusCode::OpUnsupported.into()),
        }
    }
}
