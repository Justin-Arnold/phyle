//! Native SFTP over `russh`: an SSH connection per remote for browsing, and
//! another, made when the first transfer starts, so a listing never waits
//! behind a copy's data.
//!
//! The remote's paths are relative to its root folder on the server. A
//! remote with no folder set has `/` as its root and opens at the login
//! folder ([`Sftp::home`]). A connection that dies is made again on the next
//! call, and a call that only reads is tried once more on the new one.

pub mod connect;
pub mod files;
pub mod identities;
pub mod known_hosts;
pub mod target;

#[cfg(test)]
mod tests;

use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use futures::{future, stream, StreamExt};
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::protocol::{FileAttributes, OpenFlags, StatusCode};
use tokio::sync::Mutex;

use super::prompt::Asker;
use super::{object, occupied, Caps, Listing, Provider, ReadFile, Role, Stat, Walked, WriteFile};
use crate::backend::local::perms_from_mode;
use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails, EntryKind};
use crate::remote::{remote_root_uri, uri_for, RemoteConfig};
use connect::{Channel, Connection, Way};
use files::{OpenDir, Pieces, Writer};
use known_hosts::HostKeys;
use target::{Settings, Target};

/// File type bits of a mode.
const TYPE_MASK: u32 = 0o170000;
const TYPE_DIR: u32 = 0o040000;
const TYPE_FILE: u32 = 0o100000;
const TYPE_LINK: u32 = 0o120000;

/// A live connection and its SFTP channel.
struct Live {
    /// Shared by both roles after a login that asked the person.
    connection: Arc<Connection>,
    channel: Arc<Channel>,
    /// The jump hosts or `ProxyCommand` the connection runs through, kept
    /// while it's used.
    way: Option<Arc<Way>>,
}

/// What every role's view of one remote shares.
pub struct Shared {
    target: Target,
    settings: Arc<Settings>,
    host_keys: Arc<HostKeys>,
    /// Who answers what the server asks at a login, such as a code.
    asker: Option<Arc<dyn Asker>>,
    /// Whether a login asked the person: transfers then use browsing's
    /// connection rather than log in again and ask again.
    asked: AtomicBool,
    /// The root folder on the server, absolute.
    root: String,
    /// The login folder, absolute.
    home: String,
    /// The connection for browsing, made when the remote is opened.
    browse: Mutex<Option<Arc<Live>>>,
    /// The jump hosts both roles' connections go through, logged into once.
    way: Mutex<Option<Arc<Way>>>,
    /// The connection for transfers, made when the first one starts. A copy
    /// fills a connection's buffers for as long as it runs, and a listing
    /// sharing it waited behind them: 126 ms for `/etc` on agents during a
    /// 116 MB/s download, against 11 ms on a connection of its own.
    transfer: Mutex<Option<Arc<Live>>>,
}

/// One remote, as seen by one role.
#[derive(Clone)]
pub struct Sftp {
    shared: Arc<Shared>,
    role: Role,
}

/// Why a call failed: connecting, or the call itself.
enum Failure {
    Connect(Error),
    Sftp(SftpError),
}

impl Sftp {
    /// Copies may reuse a directory, manual creation always needs a free name.
    async fn make_folder(&self, inner: &str, reuse: bool) -> Result<()> {
        let path = self.path(inner)?;
        let made = self
            .call(false, |channel| {
                let path = path.clone();
                async move {
                    channel
                        .raw
                        .mkdir(path, FileAttributes::empty())
                        .await
                        .map(|_| ())
                }
            })
            .await;
        match made {
            Ok(()) => Ok(()),
            Err(failure) => match self.lstat(inner).await {
                Ok(attrs) if reuse && is_dir(&attrs) => Ok(()),
                Ok(_) => Err(occupied(self.uri(inner))),
                _ => Err(self.fault(ErrorKind::RemoteFailed, inner, failure)),
            },
        }
    }

    /// Connects to the remote `config` describes, reading the user's SSH
    /// settings with `ssh -G`. What the server asks at a login goes to
    /// `asker`, unless the work is quiet.
    pub async fn open(
        config: &RemoteConfig,
        host_keys: Arc<HostKeys>,
        asker: Option<Arc<dyn Asker>>,
    ) -> Result<Self> {
        let target = Target::of(config)?;
        let settings = target::settings(&target).await?;
        let settings = target::follow(settings, |hop| target::hop_settings(&target, hop)).await?;
        Self::open_with(target, settings, host_keys, asker).await
    }

    /// Connects to `target` with `settings` already read.
    pub async fn open_with(
        target: Target,
        settings: Settings,
        host_keys: Arc<HostKeys>,
        asker: Option<Arc<dyn Asker>>,
    ) -> Result<Self> {
        let settings = Arc::new(settings);
        let way = Mutex::new(None);
        let (live, asked) = connect_live(
            &target,
            settings.clone(),
            host_keys.clone(),
            asker.clone(),
            &way,
        )
        .await?;
        let live = Arc::new(live);
        let uri = remote_root_uri(&target.remote);
        let channel = live.channel.clone();

        let home = realpath(&channel, ".").await.map_err(|error| {
            Error::new(
                ErrorKind::RemoteFailed,
                format!("The server didn't say where the login folder is: {error}"),
            )
            .at(&uri)
        })?;
        let root = match target.root.as_deref().map(str::trim) {
            None | Some("") => "/".to_string(),
            Some(root) => {
                let wanted = if root.starts_with('/') {
                    root.to_string()
                } else {
                    join(&home, root)
                };
                let missing = || {
                    Error::new(
                        ErrorKind::RemoteConfig,
                        format!("The folder {wanted} doesn't exist on the server."),
                    )
                    .at(&uri)
                };
                let resolved = realpath(&channel, &wanted).await.map_err(|_| missing())?;
                match channel.raw.stat(resolved.as_str()).await {
                    Ok(attrs) if is_dir(&attrs.attrs) => resolved,
                    _ => return Err(missing()),
                }
            }
        };

        Ok(Self {
            shared: Arc::new(Shared {
                target,
                settings,
                host_keys,
                asker,
                asked: AtomicBool::new(asked),
                root,
                home,
                browse: Mutex::new(Some(live)),
                way,
                transfer: Mutex::new(None),
            }),
            role: Role::Browse,
        })
    }

    /// The same remote, for `role`.
    pub fn for_role(&self, role: Role) -> Self {
        Self {
            shared: self.shared.clone(),
            role,
        }
    }

    /// What every role's view shares, for telling whether anything still
    /// holds the remote.
    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// Where this role's connection is kept.
    fn slot(&self) -> &Mutex<Option<Arc<Live>>> {
        match self.role {
            Role::Browse => &self.shared.browse,
            Role::Transfer => &self.shared.transfer,
        }
    }

    /// This role's live connection, made if there's none or it died. A
    /// login made here asks the person only when the work isn't quiet.
    async fn live(&self) -> Result<Arc<Live>> {
        let mut held = self.slot().lock().await;
        if let Some(live) = held.as_ref() {
            if !live.connection.is_closed() {
                return Ok(live.clone());
            }
        }
        if self.role == Role::Transfer && self.shared.asked.load(Ordering::Relaxed) {
            // A code is asked once per connection: transfers open a channel
            // on browsing's, while it's up.
            let browse = self.shared.browse.lock().await.clone();
            if let Some(browse) = browse.filter(|browse| !browse.connection.is_closed()) {
                let channel =
                    connect::open_channel(&browse.connection, &self.shared.target.remote).await?;
                let live = Arc::new(Live {
                    connection: browse.connection.clone(),
                    channel: Arc::new(channel),
                    way: browse.way.clone(),
                });
                *held = Some(live.clone());
                return Ok(live);
            }
        }
        let (live, asked) = connect_live(
            &self.shared.target,
            self.shared.settings.clone(),
            self.shared.host_keys.clone(),
            self.shared.asker.clone(),
            &self.shared.way,
        )
        .await?;
        if asked {
            self.shared.asked.store(true, Ordering::Relaxed);
        }
        let live = Arc::new(live);
        *held = Some(live.clone());
        Ok(live)
    }

    /// Drops `live` if it's still this role's connection.
    async fn forget(&self, live: &Arc<Live>) {
        let mut held = self.slot().lock().await;
        if held
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, live))
        {
            *held = None;
        }
    }

    /// This role's channel, on its live connection.
    async fn channel(&self) -> Result<(Arc<Live>, Arc<Channel>)> {
        let live = self.live().await?;
        let channel = live.channel.clone();
        Ok((live, channel))
    }

    /// Runs `call` on this role's channel. When the connection was lost, it's
    /// dropped, and with `again` the call is made once more on a new one.
    async fn call<T, F, Fut>(&self, again: bool, call: F) -> std::result::Result<T, Failure>
    where
        F: Fn(Arc<Channel>) -> Fut,
        Fut: Future<Output = std::result::Result<T, SftpError>>,
    {
        let (live, channel) = self.channel().await.map_err(Failure::Connect)?;
        match call(channel).await {
            Err(error) if is_lost(&error) => {
                self.forget(&live).await;
                if !again {
                    return Err(Failure::Sftp(error));
                }
                let (_, channel) = self.channel().await.map_err(Failure::Connect)?;
                call(channel).await.map_err(Failure::Sftp)
            }
            result => result.map_err(Failure::Sftp),
        }
    }

    /// Where `inner` is on the server.
    fn path(&self, inner: &str) -> Result<String> {
        let cleaned = object::clean(inner);
        let mut parts = Vec::new();
        for part in cleaned.split('/') {
            match part {
                "" | "." => {}
                ".." => {
                    return Err(
                        Error::new(ErrorKind::InvalidPath, "Remote path escapes its root.")
                            .at(self.uri(inner)),
                    )
                }
                part => parts.push(part),
            }
        }
        Ok(join(&self.shared.root, &parts.join("/")))
    }

    /// The error for a failed call on `inner`, as `kind` unless the failure
    /// says something more precise.
    fn fault(&self, kind: ErrorKind, inner: &str, failure: Failure) -> Error {
        match failure {
            Failure::Connect(error) => error,
            Failure::Sftp(error) => sftp_error(kind, &error).at(self.uri(inner)),
        }
    }

    async fn lstat(&self, inner: &str) -> std::result::Result<FileAttributes, Failure> {
        let path = self.path(inner).map_err(Failure::Connect)?;
        self.call(true, |channel| {
            let path = path.clone();
            async move { channel.raw.lstat(path).await.map(|attrs| attrs.attrs) }
        })
        .await
    }

    /// The server's own path for `inner`, its links followed.
    async fn resolve(&self, inner: &str) -> std::result::Result<String, Failure> {
        let path = self.path(inner).map_err(Failure::Connect)?;
        self.call(true, |channel| {
            let path = path.clone();
            async move { realpath(&channel, &path).await }
        })
        .await
    }

    async fn stat_attrs(&self, inner: &str) -> std::result::Result<FileAttributes, Failure> {
        let path = self.path(inner).map_err(Failure::Connect)?;
        self.call(true, |channel| {
            let path = path.clone();
            async move { channel.raw.stat(path).await.map(|attrs| attrs.attrs) }
        })
        .await
    }

    /// The entries of the folder at `path`, read in one go.
    async fn read_folder(
        &self,
        path: &str,
    ) -> std::result::Result<Vec<(String, FileAttributes)>, Failure> {
        let (channel, handle) = self
            .call(true, |channel| {
                let path = path.to_string();
                async move {
                    let handle = channel.raw.opendir(path).await?.handle;
                    Ok((channel, handle))
                }
            })
            .await?;
        let folder = OpenDir::new(channel.clone(), handle);
        let mut found = Vec::new();
        loop {
            match channel.raw.readdir(folder.handle()).await {
                Ok(name) => found.extend(
                    name.files
                        .into_iter()
                        .filter(|file| file.filename != "." && file.filename != "..")
                        .map(|file| (file.filename, file.attrs)),
                ),
                Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => break,
                Err(error) => return Err(Failure::Sftp(error)),
            }
        }
        folder.close().await;
        Ok(found)
    }

    /// The entry for `name` in the folder `folder`, with a symlink's kind
    /// taken from what it points to.
    async fn entry(
        &self,
        channel: &Channel,
        folder: &str,
        name: String,
        attrs: FileAttributes,
    ) -> Entry {
        let inner = if folder.is_empty() {
            name.clone()
        } else {
            format!("{folder}/{name}")
        };
        let is_symlink = mode_type(&attrs) == TYPE_LINK;
        let shown = if is_symlink {
            match self.path(&inner) {
                Ok(path) => channel.raw.stat(path).await.map(|target| target.attrs).ok(),
                Err(_) => None,
            }
        } else {
            Some(attrs)
        };
        let kind = match &shown {
            Some(attrs) => kind_of(attrs),
            None => EntryKind::Symlink,
        };
        let size = shown
            .as_ref()
            .filter(|attrs| kind_of(attrs) == EntryKind::File)
            .and_then(|attrs| attrs.size);

        Entry {
            is_hidden: name.starts_with('.'),
            path: uri_for(&self.shared.target.remote, &inner),
            name,
            kind,
            size,
            modified_at: shown.as_ref().and_then(|attrs| attrs.mtime).map(u64::from),
            is_symlink,
            is_readonly: shown.as_ref().is_some_and(is_readonly),
            tag_color: None,
            error: None,
        }
    }

    async fn delete_tree(&self, inner: &str) -> std::result::Result<(), Failure> {
        let path = self.path(inner).map_err(Failure::Connect)?;
        for (name, attrs) in self.read_folder(&path).await? {
            let child = format!("{}/{name}", object::clean(inner));
            if mode_type(&attrs) == TYPE_DIR {
                Box::pin(self.delete_tree(&child)).await?;
            } else {
                let child_path = self.path(&child).map_err(Failure::Connect)?;
                self.call(false, |channel| {
                    let child_path = child_path.clone();
                    async move { channel.raw.remove(child_path).await.map(|_| ()) }
                })
                .await?;
            }
        }
        self.call(false, |channel| {
            let path = path.clone();
            async move { channel.raw.rmdir(path).await.map(|_| ()) }
        })
        .await
    }
}

/// Connects and opens a channel, through the jump hosts kept in `way` if
/// the settings name any, saying whether the login asked the person.
async fn connect_live(
    target: &Target,
    settings: Arc<Settings>,
    host_keys: Arc<HostKeys>,
    asker: Option<Arc<dyn Asker>>,
    way: &Mutex<Option<Arc<Way>>>,
) -> Result<(Live, bool)> {
    let through = if settings.through.is_empty() {
        None
    } else {
        let mut held = way.lock().await;
        match held.as_ref().filter(|way| !way.is_closed()) {
            Some(way) => Some(way.clone()),
            None => {
                let made = Arc::new(connect::jump(target, &settings, host_keys.clone()).await?);
                *held = Some(made.clone());
                Some(made)
            }
        }
    };
    let connected = connect::connect(target, settings, host_keys, asker, through).await?;
    let channel = Arc::new(connect::open_channel(&connected.connection, &target.remote).await?);
    Ok((
        Live {
            connection: Arc::new(connected.connection),
            channel,
            way: connected.way,
        },
        connected.asked,
    ))
}

async fn realpath(channel: &Channel, path: &str) -> std::result::Result<String, SftpError> {
    let name = channel.raw.realpath(path).await?;
    name.files
        .into_iter()
        .next()
        .map(|file| file.filename)
        .ok_or_else(|| SftpError::UnexpectedBehavior("realpath gave no name".to_string()))
}

/// `child` under the folder `parent`, both on the server.
fn join(parent: &str, child: &str) -> String {
    let child = child.trim_matches('/');
    if child.is_empty() {
        parent.to_string()
    } else if parent.ends_with('/') {
        format!("{parent}{child}")
    } else {
        format!("{parent}/{child}")
    }
}

/// `path` relative to `root`, when it's at or under it.
fn inside(root: &str, path: &str) -> Option<String> {
    if root == "/" {
        return Some(path.trim_matches('/').to_string());
    }
    let rest = path.strip_prefix(root.trim_end_matches('/'))?;
    if rest.is_empty() {
        Some(String::new())
    } else {
        rest.strip_prefix('/')
            .map(|rest| rest.trim_matches('/').to_string())
    }
}

/// Whether the connection under a call was lost, rather than the call
/// refused.
fn is_lost(error: &SftpError) -> bool {
    matches!(error, SftpError::UnexpectedBehavior(_) | SftpError::IO(_))
}

fn sftp_error(kind: ErrorKind, error: &SftpError) -> Error {
    match error {
        SftpError::Status(status) => {
            let message = match status.status_code {
                StatusCode::NoSuchFile => "No such file or folder.".to_string(),
                StatusCode::PermissionDenied => "Permission denied.".to_string(),
                StatusCode::OpUnsupported => {
                    return Error::new(ErrorKind::Unsupported, "The server doesn't support this.")
                }
                _ if !status.error_message.trim().is_empty() => status.error_message.clone(),
                code => format!("The server refused: {code}."),
            };
            Error::new(kind, message)
        }
        SftpError::Timeout => Error::new(
            ErrorKind::TimedOut,
            format!(
                "The server didn't answer for {} seconds.",
                connect::REQUEST_LIMIT
            ),
        ),
        error if is_lost(error) => Error::new(
            ErrorKind::RemoteUnreachable,
            format!("The connection to the server was lost: {error}"),
        ),
        error => Error::new(kind, error.to_string()),
    }
}

fn mode_type(attrs: &FileAttributes) -> u32 {
    attrs.permissions.unwrap_or(0) & TYPE_MASK
}

fn is_dir(attrs: &FileAttributes) -> bool {
    mode_type(attrs) == TYPE_DIR
}

fn kind_of(attrs: &FileAttributes) -> EntryKind {
    match mode_type(attrs) {
        TYPE_DIR => EntryKind::Directory,
        TYPE_FILE => EntryKind::File,
        TYPE_LINK => EntryKind::Symlink,
        _ => EntryKind::Other,
    }
}

fn is_readonly(attrs: &FileAttributes) -> bool {
    attrs.permissions.is_some_and(|mode| mode & 0o222 == 0)
}

fn stat_of(attrs: &FileAttributes) -> Stat {
    let kind = kind_of(attrs);
    Stat {
        size: if kind == EntryKind::File {
            attrs.size.unwrap_or(0)
        } else {
            0
        },
        kind,
        modified_at: attrs.mtime.map(u64::from),
    }
}

fn is_missing(failure: &Failure) -> bool {
    matches!(failure, Failure::Sftp(SftpError::Status(status)) if status.status_code == StatusCode::NoSuchFile)
}

#[async_trait]
impl Provider for Sftp {
    fn uri(&self, inner: &str) -> String {
        uri_for(&self.shared.target.remote, &object::clean(inner))
    }

    /// The login folder when it's inside the root, otherwise the root.
    fn home(&self) -> String {
        let inner = inside(&self.shared.root, &self.shared.home).unwrap_or_default();
        uri_for(&self.shared.target.remote, &inner)
    }

    fn caps(&self) -> Caps {
        Caps {
            rename: true,
            copy: false,
            copy_if_absent: false,
            write_if_absent: true,
            rename_if_absent: true,
        }
    }

    async fn check(&self) -> Result<()> {
        self.stat_attrs("")
            .await
            .map(|_| ())
            .map_err(|failure| self.fault(ErrorKind::RemoteFailed, "", failure))
    }

    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        let path = self.path(inner)?;
        let (channel, handle) = self
            .call(true, |channel| {
                let path = path.clone();
                async move {
                    let handle = channel.raw.opendir(path).await?.handle;
                    Ok((channel, handle))
                }
            })
            .await
            .map_err(|failure| {
                let kind = match &failure {
                    Failure::Sftp(SftpError::Status(status)) => match status.status_code {
                        StatusCode::NoSuchFile => ErrorKind::Missing,
                        StatusCode::PermissionDenied => ErrorKind::Denied,
                        _ => ErrorKind::RemoteFailed,
                    },
                    _ => ErrorKind::RemoteFailed,
                };
                self.fault(kind, inner, failure)
            })?;
        let folder = object::clean(inner);
        let uri = self.uri(inner);

        let open = OpenDir::new(channel, handle);
        Ok(stream::unfold(Some(open), move |state| {
            let folder = folder.clone();
            let uri = uri.clone();
            async move {
                let open = state?;
                match open.channel().raw.readdir(open.handle()).await {
                    Ok(name) => {
                        let channel = open.channel().clone();
                        let entries = future::join_all(
                            name.files
                                .into_iter()
                                .filter(|file| file.filename != "." && file.filename != "..")
                                .map(|file| {
                                    self.entry(&channel, &folder, file.filename, file.attrs)
                                }),
                        )
                        .await;
                        Some((Ok(entries), Some(open)))
                    }
                    Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => {
                        open.close().await;
                        None
                    }
                    Err(error) => Some((
                        Err(sftp_error(ErrorKind::RemoteFailed, &error).at(&uri)),
                        None,
                    )),
                }
            }
        })
        .boxed())
    }

    async fn walk(&self, inner: &str) -> Result<Vec<Walked>> {
        let mut walked = Vec::new();
        let mut folders = vec![object::clean(inner)];
        while let Some(folder) = folders.pop() {
            let path = self.path(&folder)?;
            let found = self
                .read_folder(&path)
                .await
                .map_err(|failure| self.fault(ErrorKind::RemoteFailed, &folder, failure))?;
            for (name, attrs) in found {
                let child = if folder.is_empty() {
                    name
                } else {
                    format!("{folder}/{name}")
                };
                let kind = kind_of(&attrs);
                if kind == EntryKind::Directory {
                    folders.push(child.clone());
                }
                walked.push(Walked { inner: child, kind });
            }
        }
        Ok(walked)
    }

    async fn stat(&self, inner: &str) -> Result<Stat> {
        self.stat_attrs(inner)
            .await
            .map(|attrs| stat_of(&attrs))
            .map_err(|failure| self.fault(ErrorKind::RemoteStatFailed, inner, failure))
    }

    async fn real_path(&self, inner: &str) -> Result<Option<String>> {
        self.resolve(inner)
            .await
            .map(Some)
            .map_err(|failure| self.fault(ErrorKind::RemoteStatFailed, inner, failure))
    }

    async fn lookup(&self, inner: &str) -> Result<Option<Stat>> {
        match self.stat_attrs(inner).await {
            Ok(attrs) => Ok(Some(stat_of(&attrs))),
            Err(failure) if is_missing(&failure) => Ok(None),
            Err(failure) => Err(self.fault(ErrorKind::RemoteStatFailed, inner, failure)),
        }
    }

    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        let link = self
            .lstat(inner)
            .await
            .map_err(|failure| self.fault(ErrorKind::RemoteStatFailed, inner, failure))?;
        let is_symlink = mode_type(&link) == TYPE_LINK;
        let attrs = if is_symlink {
            self.stat_attrs(inner).await.unwrap_or(link)
        } else {
            link
        };
        let kind = kind_of(&attrs);

        Ok(EntryDetails {
            path: self.uri(inner),
            kind,
            size: (kind == EntryKind::File).then(|| attrs.size.unwrap_or(0)),
            modified_at: attrs.mtime.map(u64::from),
            created_at: None,
            accessed_at: attrs.atime.map(u64::from),
            is_hidden: object::leaf(inner).starts_with('.'),
            is_symlink,
            is_readonly: is_readonly(&attrs),
            permissions: attrs
                .permissions
                .map(|mode| perms_from_mode(mode & 0o7777, attrs.uid, attrs.gid, false)),
        })
    }

    async fn open_read(&self, inner: &str) -> Result<Box<dyn ReadFile>> {
        let path = self.path(inner)?;
        let (channel, handle) = self
            .call(true, |channel| {
                let path = path.clone();
                async move {
                    let handle = channel
                        .raw
                        .open(path, OpenFlags::READ, FileAttributes::empty())
                        .await?
                        .handle;
                    Ok((channel, handle))
                }
            })
            .await
            .map_err(|failure| self.fault(ErrorKind::RemoteFailed, inner, failure))?;
        Ok(Box::new(Pieces::reader(channel, handle, self.uri(inner))))
    }

    async fn open_write(&self, inner: &str, if_absent: bool) -> Result<Box<dyn WriteFile>> {
        let path = self.path(inner)?;
        let flags = if if_absent {
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE
        } else {
            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::TRUNCATE
        };
        let opened = self
            .call(false, |channel| {
                let path = path.clone();
                async move {
                    let handle = channel
                        .raw
                        .open(path, flags, FileAttributes::empty())
                        .await?
                        .handle;
                    Ok((channel, handle))
                }
            })
            .await;
        match opened {
            Ok((channel, handle)) => Ok(Box::new(Writer::new(channel, handle, self.uri(inner)))),
            Err(failure) => {
                if if_absent && self.lstat(inner).await.is_ok() {
                    return Err(occupied(self.uri(inner)));
                }
                Err(self.fault(ErrorKind::RemoteFailed, inner, failure))
            }
        }
    }

    async fn create_folder(&self, inner: &str) -> Result<()> {
        self.make_folder(inner, true).await
    }

    async fn create_new_folder(&self, inner: &str) -> Result<()> {
        self.make_folder(inner, false).await
    }

    async fn create_file(&self, inner: &str) -> Result<()> {
        let path = self.path(inner)?;
        let made = self
            .call(false, |channel| {
                let path = path.clone();
                async move {
                    let handle = channel
                        .raw
                        .open(
                            path,
                            OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                            FileAttributes::empty(),
                        )
                        .await?
                        .handle;
                    channel.raw.close(handle).await.map(|_| ())
                }
            })
            .await;
        match made {
            Ok(()) => Ok(()),
            Err(failure) => {
                if self.lstat(inner).await.is_ok() {
                    return Err(occupied(self.uri(inner)));
                }
                Err(self.fault(ErrorKind::RemoteFailed, inner, failure))
            }
        }
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let source = self.path(from)?;
        let target = self.path(to)?;
        let rename = |posix_ok: bool| {
            let source = source.clone();
            let target = target.clone();
            move |channel: Arc<Channel>| {
                let source = source.clone();
                let target = target.clone();
                async move {
                    if posix_ok && channel.posix_rename {
                        channel.raw.posix_rename(source, target).await.map(|_| ())
                    } else {
                        channel.raw.rename(source, target).await.map(|_| ())
                    }
                }
            }
        };

        let failure = match self.call(false, rename(true)).await {
            Ok(()) => return Ok(()),
            Err(failure) => failure,
        };

        // Without posix-rename, SFTP's rename won't replace a file, so the
        // old file is removed first.
        let posix = match self.channel().await {
            Ok((_, channel)) => channel.posix_rename,
            Err(error) => return Err(error),
        };
        if !posix && matches!(self.lstat(to).await, Ok(attrs) if !is_dir(&attrs)) {
            self.remove_file(to).await?;
            return self
                .call(false, rename(false))
                .await
                .map_err(|failure| self.fault(ErrorKind::RemoteFailed, from, failure));
        }
        Err(self.fault(ErrorKind::RemoteFailed, from, failure))
    }

    /// SFTP's own rename, not the posix-rename extension, refuses to
    /// replace what's at `to`.
    async fn rename_if_absent(&self, from: &str, to: &str) -> Result<()> {
        let source = self.path(from)?;
        let target = self.path(to)?;
        let renamed = self
            .call(false, |channel: Arc<Channel>| {
                let source = source.clone();
                let target = target.clone();
                async move { channel.raw.rename(source, target).await.map(|_| ()) }
            })
            .await;
        match renamed {
            Ok(()) => Ok(()),
            Err(_) if self.lstat(to).await.is_ok() => Err(occupied(self.uri(to))),
            Err(failure) => Err(self.fault(ErrorKind::RemoteFailed, from, failure)),
        }
    }

    async fn delete(&self, inner: &str) -> Result<()> {
        let attrs = self
            .lstat(inner)
            .await
            .map_err(|failure| self.fault(ErrorKind::RemoteStatFailed, inner, failure))?;
        if is_dir(&attrs) {
            self.delete_tree(inner)
                .await
                .map_err(|failure| self.fault(ErrorKind::RemoteDeleteFailed, inner, failure))
        } else {
            self.remove_file(inner).await
        }
    }

    async fn remove_file(&self, inner: &str) -> Result<()> {
        let path = self.path(inner)?;
        self.call(false, |channel| {
            let path = path.clone();
            async move { channel.raw.remove(path).await.map(|_| ()) }
        })
        .await
        .map_err(|failure| self.fault(ErrorKind::RemoteDeleteFailed, inner, failure))
    }

    /// Sets the access time too, as SFTP sets both or neither: to now, as
    /// the file was just written.
    async fn set_modified(&self, inner: &str, at: SystemTime) -> Result<()> {
        let seconds = |time: SystemTime| {
            time.duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|since| u32::try_from(since.as_secs()).ok())
        };
        let Some(modified) = seconds(at) else {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "SFTP can't keep a modified time before 1970 or after 2106.",
            )
            .at(self.uri(inner)));
        };
        let path = self.path(inner)?;
        let attrs = FileAttributes {
            atime: Some(seconds(SystemTime::now()).unwrap_or(modified)),
            mtime: Some(modified),
            ..FileAttributes::empty()
        };
        self.call(false, |channel| {
            let path = path.clone();
            let attrs = attrs.clone();
            async move { channel.raw.setstat(path, attrs).await.map(|_| ()) }
        })
        .await
        .map_err(|failure| self.fault(ErrorKind::RemoteFailed, inner, failure))
    }

    async fn chmod(&self, inner: &str, mode: u32, recursive: bool) -> Result<()> {
        if recursive {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "Changing the permissions of everything inside a folder isn't available over SFTP.",
            )
            .at(self.uri(inner)));
        }
        let path = self.path(inner)?;
        let attrs = FileAttributes {
            permissions: Some(mode & 0o7777),
            ..FileAttributes::empty()
        };
        self.call(false, |channel| {
            let path = path.clone();
            let attrs = attrs.clone();
            async move { channel.raw.setstat(path, attrs).await.map(|_| ()) }
        })
        .await
        .map_err(|failure| self.fault(ErrorKind::RemoteFailed, inner, failure))
    }
}
