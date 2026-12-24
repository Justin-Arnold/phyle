//! Native SMB over `smb2`: an SMB connection per remote for browsing, and
//! another, made when the first transfer starts, so a listing never waits
//! behind a copy's data.
//!
//! A remote is one share, rooted at a folder in it, or a whole server, whose
//! shares are the folders at its top. Each connection connects a share when
//! it's first used and keeps it. Calls on a share run side by side over the
//! connection; only connecting a share or listing the shares waits for the
//! connection's client.
//!
//! A connection that dies is made again on the next call, and a call that
//! only reads is tried once more on the new one.

pub mod connect;
pub mod files;
pub mod target;

#[cfg(test)]
pub(crate) mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use futures::{stream, StreamExt};
use smb2::client::Connection;
use smb2::pack::FileTime;
use smb2::types::status::NtStatus;
use smb2::{
    DirectoryEntry, ErrorKind as SmbKind, FileInfo, FileTimes, RenameOptions, SmbClient, Tree,
};
use tokio::sync::Mutex;

use super::{object, occupied, Caps, Listing, Provider, ReadFile, Role, Stat, Walked, WriteFile};
use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails, EntryKind};
use crate::remote::{remote_root_uri, uri_for, RemoteConfig};
use connect::{is_lost, smb_error};
use files::{Pieces, Writer};
use target::Target;

pub use target::is_smb_scheme;

/// A share connected on one connection.
#[derive(Clone)]
struct Share {
    tree: Arc<Tree>,
    /// The connection the share is on, cloned for each call.
    connection: Connection,
}

/// A live connection, logged in.
struct Live {
    /// For what only the client does: listing and connecting shares.
    client: Mutex<SmbClient>,
    /// The connection itself, to tell when it's lost.
    connection: Connection,
    /// The shares connected so far, by their name in lower case.
    shares: std::sync::Mutex<HashMap<String, Share>>,
    /// The server's share names, as its listing last gave them.
    share_names: std::sync::Mutex<Kept>,
}

/// How long a server's share names are kept. Asking took 165 ms on the NAS,
/// on every listing of its top; a share added on the server shows within
/// this long, or at once after a connection check.
const KEEP_SHARE_NAMES: Duration = Duration::from_secs(60);

/// How long to check for a delete held up by an open handle, such as a preview.
const CHECK_DELETES_FOR: Duration = Duration::from_secs(60);

/// Share names and when they were listed.
#[derive(Default)]
struct Kept(Option<(Instant, Vec<String>)>);

impl Kept {
    fn get(&self, now: Instant) -> Option<Vec<String>> {
        self.0
            .as_ref()
            .filter(|(at, _)| now.saturating_duration_since(*at) < KEEP_SHARE_NAMES)
            .map(|(_, names)| names.clone())
    }

    fn put(&mut self, now: Instant, names: Vec<String>) {
        self.0 = Some((now, names));
    }
}

impl Live {
    fn new(client: SmbClient) -> Self {
        Self {
            connection: client.connection().clone(),
            client: Mutex::new(client),
            shares: std::sync::Mutex::new(HashMap::new()),
            share_names: std::sync::Mutex::default(),
        }
    }

    fn is_lost(&self) -> bool {
        self.connection.is_disconnected()
    }
}

/// What every role's view of one remote shares.
pub struct Shared {
    target: Target,
    /// The connection for browsing, made when the remote is opened.
    browse: Mutex<Option<Arc<Live>>>,
    /// The connection for transfers, made when the first one starts. On the
    /// NAS, a listing behind a download on one connection took 68 ms,
    /// against 18 ms on a connection of its own.
    transfer: Mutex<Option<Arc<Live>>>,
    /// Successful deletes on either connection, oldest first.
    deleted: std::sync::Mutex<VecDeque<(Instant, String)>>,
}

/// One remote, as seen by one role.
#[derive(Clone)]
pub struct Smb {
    shared: Arc<Shared>,
    role: Role,
}

/// Why a call failed.
enum Failure {
    /// Connecting or logging in.
    Connect(Error),
    /// Connecting the share.
    Share(String, smb2::Error),
    /// The call itself.
    Call(smb2::Error),
}

impl Failure {
    fn is_lost(&self) -> bool {
        match self {
            Failure::Connect(_) => false,
            Failure::Share(_, error) | Failure::Call(error) => is_lost(error),
        }
    }

    fn is_missing(&self) -> bool {
        match self {
            Failure::Connect(_) => false,
            Failure::Share(_, error) | Failure::Call(error) => error.kind() == SmbKind::NotFound,
        }
    }
}

/// Where an item is: the top of a server, or a path in one of its shares.
enum Place {
    Top,
    In { share: String, path: String },
}

impl Smb {
    /// Copies may reuse a directory, manual creation always needs a free name.
    async fn make_folder(&self, inner: &str, reuse: bool) -> Result<()> {
        let (share, path) = self.place_to_change(inner)?;
        let made = self
            .call(&share, false, |tree, mut connection| {
                let path = path.clone();
                async move { tree.create_directory(&mut connection, &path).await }
            })
            .await;
        match made {
            Ok(()) => Ok(()),
            Err(failure) => match self.info(inner).await {
                Ok(Some(info)) if reuse && info.is_directory => Ok(()),
                Ok(Some(_)) => Err(occupied(self.uri(inner))),
                _ => Err(self.fault(ErrorKind::RemoteFailed, inner, failure)),
            },
        }
    }

    /// Connects to the remote `config` describes. A share remote checks its
    /// share and folder too, so a wrong one is found when it's saved.
    pub async fn open(config: &RemoteConfig) -> Result<Self> {
        let target = Target::of(config)?;
        let client = connect::connect(&target).await?;
        let smb = Self {
            shared: Arc::new(Shared {
                target,
                browse: Mutex::new(Some(Arc::new(Live::new(client)))),
                transfer: Mutex::new(None),
                deleted: std::sync::Mutex::default(),
            }),
            role: Role::Browse,
        };
        let target = &smb.shared.target;
        if let Some(share) = &target.share {
            let uri = remote_root_uri(&target.remote);
            let refuse =
                |message: String| Err(Error::new(ErrorKind::RemoteConfig, message).at(&uri));
            match smb.info("").await {
                Ok(Some(info)) if info.is_directory => {}
                Ok(Some(_)) => {
                    return refuse(format!(
                        "{} in the share {share} is a file, not a folder.",
                        target.root
                    ))
                }
                Ok(None) => {
                    return refuse(format!(
                        "The folder {} doesn't exist in the share {share}.",
                        target.root
                    ))
                }
                // A missing share is reported as the remote's settings.
                Err(failure) => return Err(smb.fault(ErrorKind::RemoteFailed, "", failure)),
            }
        }
        Ok(smb)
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

    fn slot(&self) -> &Mutex<Option<Arc<Live>>> {
        match self.role {
            Role::Browse => &self.shared.browse,
            Role::Transfer => &self.shared.transfer,
        }
    }

    /// This role's live connection, made if there's none or it died.
    async fn live(&self) -> Result<Arc<Live>> {
        let mut held = self.slot().lock().await;
        if let Some(live) = held.as_ref() {
            if !live.is_lost() {
                return Ok(live.clone());
            }
        }
        let live = Arc::new(Live::new(connect::connect(&self.shared.target).await?));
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

    /// The share `name` on `live`, connected if it isn't yet.
    async fn share_on(&self, live: &Live, name: &str) -> std::result::Result<Share, Failure> {
        let key = name.to_lowercase();
        if let Some(share) = live
            .shares
            .lock()
            .ok()
            .and_then(|shares| shares.get(&key).cloned())
        {
            return Ok(share);
        }
        let mut client = live.client.lock().await;
        // Another call may have connected it while this one waited.
        if let Some(share) = live
            .shares
            .lock()
            .ok()
            .and_then(|shares| shares.get(&key).cloned())
        {
            return Ok(share);
        }
        let tree = client
            .connect_share(name)
            .await
            .map_err(|error| Failure::Share(name.to_string(), error))?;
        let connection = client
            .connection_for(&tree)
            .map_err(|error| Failure::Share(name.to_string(), error))?;
        let share = Share {
            tree: Arc::new(tree),
            connection,
        };
        if let Ok(mut shares) = live.shares.lock() {
            shares.insert(key, share.clone());
        }
        Ok(share)
    }

    /// Runs `call` on the share `share`. When the connection was lost it's
    /// dropped, and the call is made once more on a new one if it hadn't
    /// reached the server or `again` says it's safe to repeat.
    async fn call<T, F, Fut>(
        &self,
        share: &str,
        again: bool,
        call: F,
    ) -> std::result::Result<T, Failure>
    where
        F: Fn(Arc<Tree>, Connection) -> Fut,
        Fut: Future<Output = smb2::Result<T>>,
    {
        let mut retried = false;
        loop {
            let live = self.live().await.map_err(Failure::Connect)?;
            let (result, sent) = match self.share_on(&live, share).await {
                Ok(on) => (
                    call(on.tree, on.connection).await.map_err(Failure::Call),
                    true,
                ),
                Err(failure) => (Err(failure), false),
            };
            match result {
                Err(failure) if failure.is_lost() => {
                    self.forget(&live).await;
                    if retried || (sent && !again) {
                        return Err(failure);
                    }
                    retried = true;
                }
                result => return result,
            }
        }
    }

    /// The server's shares, as its listing gives them. They're kept for
    /// [`KEEP_SHARE_NAMES`] on the connection; `fresh` asks the server even
    /// so, as a connection check must.
    async fn share_names(&self, fresh: bool) -> std::result::Result<Vec<String>, Failure> {
        let mut retried = false;
        loop {
            let live = self.live().await.map_err(Failure::Connect)?;
            if !fresh {
                if let Some(names) = live
                    .share_names
                    .lock()
                    .ok()
                    .and_then(|kept| kept.get(Instant::now()))
                {
                    return Ok(names);
                }
            }
            let listed = live.client.lock().await.list_shares().await;
            match listed {
                Ok(shares) => {
                    let names: Vec<String> = shares.into_iter().map(|share| share.name).collect();
                    if let Ok(mut kept) = live.share_names.lock() {
                        kept.put(Instant::now(), names.clone());
                    }
                    return Ok(names);
                }
                Err(error) if is_lost(&error) && !retried => {
                    self.forget(&live).await;
                    retried = true;
                }
                Err(error) => return Err(Failure::Call(error)),
            }
        }
    }

    /// Where `inner` is.
    fn place(&self, inner: &str) -> Result<Place> {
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
        let target = &self.shared.target;
        Ok(match &target.share {
            Some(share) => Place::In {
                share: share.clone(),
                path: object::join(&target.root, &parts.join("/")),
            },
            None if parts.is_empty() => Place::Top,
            None => Place::In {
                share: parts[0].to_string(),
                path: parts[1..].join("/"),
            },
        })
    }

    /// Where `inner` is, for a change: refused at the top of a server, where
    /// only its shares are.
    fn place_to_change(&self, inner: &str) -> Result<(String, String)> {
        match self.place(inner)? {
            Place::In { share, path } if !(self.is_server() && path.is_empty()) => {
                Ok((share, path))
            }
            _ => Err(Error::new(
                ErrorKind::Unsupported,
                "The top of a server holds only its shares, which can't be added, renamed or removed from Phyle.",
            )
            .at(self.uri(inner))),
        }
    }

    fn is_server(&self) -> bool {
        self.shared.target.share.is_none()
    }

    /// The error for a failed call on `inner`, as `kind` unless the failure
    /// says something more precise.
    fn fault(&self, kind: ErrorKind, inner: &str, failure: Failure) -> Error {
        let target = &self.shared.target;
        match failure {
            Failure::Connect(error) => error,
            Failure::Share(share, error) => {
                let message = match error.kind() {
                    SmbKind::NotFound if !self.is_server() => {
                        return Error::new(
                            ErrorKind::RemoteConfig,
                            format!("There's no share named {share} on {}.", target.host),
                        )
                        .at(remote_root_uri(&target.remote))
                    }
                    SmbKind::NotFound => format!("There's no share named {share} on the server."),
                    SmbKind::AccessDenied => format!("You don't have access to the share {share}."),
                    _ => return smb_error(kind, &error).at(self.uri(inner)),
                };
                Error::new(kind, message).at(self.uri(inner))
            }
            Failure::Call(error) => smb_error(kind, &error).at(self.uri(inner)),
        }
    }

    /// What the server says about `inner`, or `None` when it isn't there.
    async fn info(&self, inner: &str) -> std::result::Result<Option<FileInfo>, Failure> {
        let Place::In { share, path } = self.place(inner).map_err(Failure::Connect)? else {
            return Ok(None);
        };
        let found = self
            .call(&share, true, |tree, mut connection| {
                let path = path.clone();
                async move { tree.stat(&mut connection, &path).await }
            })
            .await;
        match found {
            Ok(info) => Ok(Some(info)),
            // A missing share, on a server remote, is a missing folder.
            Err(failure)
                if failure.is_missing()
                    && (matches!(failure, Failure::Call(_)) || self.is_server()) =>
            {
                Ok(None)
            }
            Err(failure) => Err(failure),
        }
    }

    /// The item `inner`, failing as `kind` when it can't be read and with
    /// "no such item" when it isn't there.
    async fn stat_of(&self, kind: ErrorKind, inner: &str) -> Result<Stat> {
        if matches!(self.place(inner)?, Place::Top) {
            return Ok(top_stat());
        }
        match self.info(inner).await {
            Ok(Some(info)) => Ok(stat_of(&info)),
            Ok(None) => Err(Error::new(kind, "No such file or folder.").at(self.uri(inner))),
            Err(failure) => Err(self.fault(kind, inner, failure)),
        }
    }

    /// The entries of the folder `path` in `share`, read in one go.
    async fn read_folder(
        &self,
        share: &str,
        path: &str,
    ) -> std::result::Result<Vec<DirectoryEntry>, Failure> {
        let entries = self
            .call(share, true, |tree, mut connection| {
                let path = path.to_string();
                async move { tree.list_directory(&mut connection, &path).await }
            })
            .await?;
        Ok(entries
            .into_iter()
            .filter(|entry| entry.name != "." && entry.name != "..")
            .collect())
    }

    /// Samba can still list a deleted name until the last reader closes it.
    fn recent_deletes(&self) -> MutexGuard<'_, VecDeque<(Instant, String)>> {
        let mut deleted = self
            .shared
            .deleted
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        while deleted
            .front()
            .is_some_and(|(when, _)| now.duration_since(*when) >= CHECK_DELETES_FOR)
        {
            deleted.pop_front();
        }
        deleted
    }

    /// Only check names we deleted that actually appear in this folder's listing.
    fn deleted_in(&self, folder: &str) -> HashSet<String> {
        self.recent_deletes()
            .iter()
            .filter_map(|(_, path)| {
                let (parent, name) = path.rsplit_once('/').unwrap_or(("", path));
                (parent == folder).then(|| name.to_string())
            })
            .collect()
    }

    /// A new item with the same name must show, as must a name we can't check.
    async fn still_deleted(&self, folder: &str, name: &str) -> bool {
        match self.info(&object::join(folder, name)).await {
            Ok(None) => true,
            Err(Failure::Call(error)) => error.status() == Some(NtStatus::DELETE_PENDING),
            _ => false,
        }
    }

    /// The entry for `found` in the folder `folder`.
    fn entry(&self, folder: &str, found: DirectoryEntry) -> Entry {
        let kind = if found.is_directory {
            EntryKind::Directory
        } else {
            EntryKind::File
        };
        Entry {
            is_hidden: found.attributes.is_hidden() || found.name.starts_with('.'),
            is_symlink: found.is_link(),
            is_readonly: found.attributes.is_readonly(),
            path: uri_for(
                &self.shared.target.remote,
                &object::join(folder, &found.name),
            ),
            size: (kind == EntryKind::File).then_some(found.size),
            modified_at: seconds(found.modified),
            name: found.name,
            kind,
            tag_color: None,
            error: None,
        }
    }

    /// The entry for the share `name` at the top of a server.
    fn share_entry(&self, name: String) -> Entry {
        Entry {
            path: uri_for(&self.shared.target.remote, &name),
            is_hidden: false,
            name,
            kind: EntryKind::Directory,
            size: None,
            modified_at: None,
            is_symlink: false,
            is_readonly: false,
            tag_color: None,
            error: None,
        }
    }

    /// Deletes the folder `path` in `share` and everything in it.
    async fn delete_tree(&self, share: &str, path: &str) -> std::result::Result<(), Failure> {
        for found in self.read_folder(share, path).await? {
            let child = object::join(path, &found.name);
            if found.is_link() {
                self.call(share, false, |tree, mut connection| {
                    let child = child.clone();
                    async move { tree.delete_link(&mut connection, &child).await }
                })
                .await?;
            } else if found.is_directory {
                Box::pin(self.delete_tree(share, &child)).await?;
            } else {
                self.call(share, false, |tree, mut connection| {
                    let child = child.clone();
                    async move { tree.delete_file(&mut connection, &child).await }
                })
                .await?;
            }
        }
        self.call(share, false, |tree, mut connection| {
            let path = path.to_string();
            async move { tree.delete_directory(&mut connection, &path).await }
        })
        .await
    }
}

/// Seconds since the Unix epoch, for a time the server set.
fn seconds(time: FileTime) -> Option<u64> {
    time.to_system_time()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|since| since.as_secs())
}

fn kind_of(info: &FileInfo) -> EntryKind {
    if info.is_directory {
        EntryKind::Directory
    } else {
        EntryKind::File
    }
}

fn stat_of(info: &FileInfo) -> Stat {
    let kind = kind_of(info);
    Stat {
        size: if kind == EntryKind::File {
            info.size
        } else {
            0
        },
        kind,
        modified_at: seconds(info.modified),
    }
}

fn top_stat() -> Stat {
    Stat {
        kind: EntryKind::Directory,
        size: 0,
        modified_at: None,
    }
}

#[async_trait]
impl Provider for Smb {
    fn uri(&self, inner: &str) -> String {
        uri_for(&self.shared.target.remote, &object::clean(inner))
    }

    fn caps(&self) -> Caps {
        Caps {
            rename: true,
            copy: true,
            copy_if_absent: false,
            write_if_absent: true,
            rename_if_absent: true,
        }
    }

    /// One share is one device. A move between two shares is a copy and a
    /// delete, so it's treated like one between disks.
    fn same_device(&self, from: &str, to: &str) -> bool {
        match (self.place(from), self.place(to)) {
            (Ok(Place::In { share: from, .. }), Ok(Place::In { share: to, .. })) => {
                from.eq_ignore_ascii_case(&to)
            }
            _ => false,
        }
    }

    async fn check(&self) -> Result<()> {
        match self.place("")? {
            Place::Top => self
                .share_names(true)
                .await
                .map(|_| ())
                .map_err(|failure| self.fault(ErrorKind::RemoteFailed, "", failure)),
            Place::In { .. } => self.stat_of(ErrorKind::RemoteFailed, "").await.map(|_| ()),
        }
    }

    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        let (share, path) = match self.place(inner)? {
            Place::Top => {
                let mut shares = self
                    .share_names(false)
                    .await
                    .map_err(|failure| self.fault(ErrorKind::RemoteFailed, inner, failure))?;
                shares.sort_by_key(|name| name.to_lowercase());
                let entries: Vec<Entry> = shares
                    .into_iter()
                    .map(|name| self.share_entry(name))
                    .collect();
                return Ok(stream::once(async move { Ok(entries) }).boxed());
            }
            Place::In { share, path } => (share, path),
        };
        let reader = self
            .call(&share, true, |tree, connection| {
                let path = path.clone();
                async move { tree.open_directory_reader(connection, &path).await }
            })
            .await
            .map_err(|failure| {
                let kind = match &failure {
                    Failure::Call(error) | Failure::Share(_, error) => match error.kind() {
                        SmbKind::NotFound => ErrorKind::Missing,
                        SmbKind::AccessDenied => ErrorKind::Denied,
                        _ => ErrorKind::RemoteFailed,
                    },
                    Failure::Connect(_) => ErrorKind::RemoteFailed,
                };
                self.fault(kind, inner, failure)
            })?;
        let folder = object::clean(inner);
        let uri = self.uri(inner);
        let deleted = self.deleted_in(&folder);

        Ok(stream::unfold(Some((reader, deleted)), move |state| {
            let folder = folder.clone();
            let uri = uri.clone();
            async move {
                let (mut reader, deleted) = state?;
                match reader.next_batch().await {
                    Ok(Some(batch)) => {
                        let mut entries = Vec::with_capacity(batch.len());
                        for found in batch {
                            if found.name == "." || found.name == ".." {
                                continue;
                            }
                            if deleted.contains(&found.name)
                                && self.still_deleted(&folder, &found.name).await
                            {
                                continue;
                            }
                            entries.push(self.entry(&folder, found));
                        }
                        Some((Ok(entries), Some((reader, deleted))))
                    }
                    Ok(None) => None,
                    Err(error) => Some((
                        Err(smb_error(ErrorKind::RemoteFailed, &error).at(&uri)),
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
            let children: Vec<(String, EntryKind)> = match self.place(&folder)? {
                Place::Top => self
                    .share_names(false)
                    .await
                    .map_err(|failure| self.fault(ErrorKind::RemoteFailed, &folder, failure))?
                    .into_iter()
                    .map(|name| (name, EntryKind::Directory))
                    .collect(),
                Place::In { share, path } => self
                    .read_folder(&share, &path)
                    .await
                    .map_err(|failure| self.fault(ErrorKind::RemoteFailed, &folder, failure))?
                    .into_iter()
                    .map(|found| {
                        let kind = if found.is_directory && !found.is_link() {
                            EntryKind::Directory
                        } else if found.is_link() {
                            EntryKind::Symlink
                        } else {
                            EntryKind::File
                        };
                        (found.name, kind)
                    })
                    .collect(),
            };
            for (name, kind) in children {
                let child = object::join(&folder, &name);
                if kind == EntryKind::Directory {
                    folders.push(child.clone());
                }
                walked.push(Walked { inner: child, kind });
            }
        }
        Ok(walked)
    }

    async fn stat(&self, inner: &str) -> Result<Stat> {
        self.stat_of(ErrorKind::RemoteStatFailed, inner).await
    }

    async fn lookup(&self, inner: &str) -> Result<Option<Stat>> {
        if matches!(self.place(inner)?, Place::Top) {
            return Ok(Some(top_stat()));
        }
        match self.info(inner).await {
            Ok(found) => Ok(found.as_ref().map(stat_of)),
            Err(failure) => Err(self.fault(ErrorKind::RemoteStatFailed, inner, failure)),
        }
    }

    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        if matches!(self.place(inner)?, Place::Top) {
            return Ok(EntryDetails {
                path: self.uri(inner),
                kind: EntryKind::Directory,
                size: None,
                modified_at: None,
                created_at: None,
                accessed_at: None,
                is_hidden: false,
                is_symlink: false,
                is_readonly: false,
                permissions: None,
            });
        }
        let info = match self.info(inner).await {
            Ok(Some(info)) => info,
            Ok(None) => {
                return Err(
                    Error::new(ErrorKind::RemoteStatFailed, "No such file or folder.")
                        .at(self.uri(inner)),
                )
            }
            Err(failure) => return Err(self.fault(ErrorKind::RemoteStatFailed, inner, failure)),
        };
        let kind = kind_of(&info);
        Ok(EntryDetails {
            path: self.uri(inner),
            kind,
            size: (kind == EntryKind::File).then_some(info.size),
            modified_at: seconds(info.modified),
            created_at: seconds(info.created),
            accessed_at: seconds(info.accessed),
            is_hidden: info.attributes.is_hidden() || object::leaf(inner).starts_with('.'),
            is_symlink: info.is_link(),
            is_readonly: info.attributes.is_readonly(),
            permissions: None,
        })
    }

    async fn open_read(&self, inner: &str) -> Result<Box<dyn ReadFile>> {
        let Place::In { share, path } = self.place(inner)? else {
            return Err(
                Error::new(ErrorKind::NotAFile, "It's a folder, not a file.").at(self.uri(inner)),
            );
        };
        let file = self
            .call(&share, true, |tree, connection| {
                let path = path.clone();
                async move { tree.open_file_reader(connection, &path).await }
            })
            .await
            .map_err(|failure| self.fault(ErrorKind::RemoteFailed, inner, failure))?;
        Ok(Box::new(Pieces::reader(file, self.uri(inner))))
    }

    async fn open_write(&self, inner: &str, if_absent: bool) -> Result<Box<dyn WriteFile>> {
        let (share, path) = self.place_to_change(inner)?;
        let opened = self
            .call(&share, false, |tree, connection| {
                let path = path.clone();
                async move {
                    if if_absent {
                        tree.create_file_writer_exclusive(connection, &path).await
                    } else {
                        tree.create_file_writer(connection, &path).await
                    }
                }
            })
            .await;
        match opened {
            Ok(file) => Ok(Box::new(Writer::new(file, self.uri(inner)))),
            Err(Failure::Call(error)) if if_absent && error.kind() == SmbKind::AlreadyExists => {
                Err(occupied(self.uri(inner)))
            }
            Err(failure) => Err(self.fault(ErrorKind::RemoteFailed, inner, failure)),
        }
    }

    async fn create_folder(&self, inner: &str) -> Result<()> {
        self.make_folder(inner, true).await
    }

    async fn create_new_folder(&self, inner: &str) -> Result<()> {
        self.make_folder(inner, false).await
    }

    async fn create_file(&self, inner: &str) -> Result<()> {
        let (share, path) = self.place_to_change(inner)?;
        let made = self
            .call(&share, false, |tree, connection| {
                let path = path.clone();
                async move {
                    tree.create_file_writer_exclusive(connection, &path)
                        .await?
                        .finish()
                        .await
                        .map(|_| ())
                }
            })
            .await;
        match made {
            Ok(()) => Ok(()),
            Err(Failure::Call(error)) if error.kind() == SmbKind::AlreadyExists => {
                Err(occupied(self.uri(inner)))
            }
            Err(_) if self.info(inner).await.is_ok_and(|info| info.is_some()) => {
                Err(occupied(self.uri(inner)))
            }
            Err(failure) => Err(self.fault(ErrorKind::RemoteFailed, inner, failure)),
        }
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let (share, source) = self.place_to_change(from)?;
        let (target_share, target) = self.place_to_change(to)?;
        if !share.eq_ignore_ascii_case(&target_share) {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "Items move between shares by a copy, not a rename.",
            )
            .at(self.uri(from)));
        }
        self.call(&share, false, |tree, mut connection| {
            let source = source.clone();
            let target = target.clone();
            async move {
                tree.rename_with(
                    &mut connection,
                    &source,
                    &target,
                    RenameOptions::new().replace_if_exists(true),
                )
                .await
            }
        })
        .await
        .map_err(|failure| self.fault(ErrorKind::RemoteFailed, from, failure))
    }

    async fn rename_if_absent(&self, from: &str, to: &str) -> Result<()> {
        let (share, source) = self.place_to_change(from)?;
        let (target_share, target) = self.place_to_change(to)?;
        if !share.eq_ignore_ascii_case(&target_share) {
            return Err(self.unsupported("Renaming between shares", from));
        }
        let renamed = self
            .call(&share, false, |tree, mut connection| {
                let source = source.clone();
                let target = target.clone();
                async move {
                    tree.rename_with(
                        &mut connection,
                        &source,
                        &target,
                        RenameOptions::new().replace_if_exists(false),
                    )
                    .await
                }
            })
            .await;
        match renamed {
            Ok(()) => Ok(()),
            Err(Failure::Call(error)) if error.kind() == SmbKind::AlreadyExists => {
                Err(occupied(self.uri(to)))
            }
            Err(failure) => Err(self.fault(ErrorKind::RemoteFailed, from, failure)),
        }
    }

    async fn copy_here(&self, from: &str, to: &str, if_absent: bool) -> Result<()> {
        let (share, source) = self.place_to_change(from)?;
        let (target_share, target) = self.place_to_change(to)?;
        if !share.eq_ignore_ascii_case(&target_share) {
            return Err(self.unsupported("Copying between shares on the server", from));
        }
        // SMB has no copy that refuses to replace, so this one looks first.
        if if_absent && self.lookup(to).await?.is_some() {
            return Err(occupied(self.uri(to)));
        }
        self.call(&share, false, |tree, mut connection| {
            let source = source.clone();
            let target = target.clone();
            async move {
                tree.server_side_copy_file(&mut connection, &source, &target)
                    .await
                    .map(|_| ())
            }
        })
        .await
        .map_err(|failure| self.fault(ErrorKind::RemoteFailed, from, failure))
    }

    async fn set_modified(&self, inner: &str, at: SystemTime) -> Result<()> {
        let (share, path) = self.place_to_change(inner)?;
        self.call(&share, false, |tree, mut connection| {
            let path = path.clone();
            async move {
                tree.set_times(&mut connection, &path, FileTimes::new().set_modified(at))
                    .await
            }
        })
        .await
        .map_err(|failure| self.fault(ErrorKind::RemoteFailed, inner, failure))
    }

    async fn delete(&self, inner: &str) -> Result<()> {
        let (share, path) = self.place_to_change(inner)?;
        let info = match self.info(inner).await {
            Ok(Some(info)) => info,
            Ok(None) => {
                return Err(
                    Error::new(ErrorKind::RemoteStatFailed, "No such file or folder.")
                        .at(self.uri(inner)),
                )
            }
            Err(failure) => return Err(self.fault(ErrorKind::RemoteStatFailed, inner, failure)),
        };
        if info.is_directory && !info.is_link() {
            self.delete_tree(&share, &path)
                .await
                .map_err(|failure| self.fault(ErrorKind::RemoteDeleteFailed, inner, failure))?;
        } else {
            self.remove_file(inner).await?;
        }
        self.recent_deletes()
            .push_back((Instant::now(), object::clean(inner)));
        Ok(())
    }

    async fn chmod(&self, inner: &str, _mode: u32, _recursive: bool) -> Result<()> {
        Err(Error::new(
            ErrorKind::Unsupported,
            "SMB shares have no Unix permissions to change.",
        )
        .at(self.uri(inner)))
    }

    async fn remove_file(&self, inner: &str) -> Result<()> {
        let (share, path) = self.place_to_change(inner)?;
        self.call(&share, false, |tree, mut connection| {
            let path = path.clone();
            async move { tree.delete_file(&mut connection, &path).await }
        })
        .await
        .map_err(|failure| self.fault(ErrorKind::RemoteDeleteFailed, inner, failure))
    }
}
