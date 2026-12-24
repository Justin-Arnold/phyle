//! The OpenDAL provider: one operator per remote, for every service Phyle
//! reaches through OpenDAL, local folders included.

pub mod options;

use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use bytes::Bytes;
use futures::{future, stream, StreamExt, TryStreamExt};
use opendal::{EntryMode, ErrorKind as DalErrorKind, Metadata, Operator};

use super::{object, occupied, Caps, Listing, Provider, ReadFile, Stat, Walked, WriteFile};
use crate::backend::local::perms_of;
use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails, EntryKind, Perms};
use crate::remote::{remote_root_uri, uri_for, RemoteConfig};

/// What a remote reached through a local folder adds to OpenDAL's stat.
#[derive(Debug, Clone, Default)]
struct Extra {
    created_at: Option<u64>,
    accessed_at: Option<u64>,
    is_readonly: Option<bool>,
    permissions: Option<Perms>,
}

/// The most entries a listing hands over at a time. It hands over fewer when
/// no more are ready yet.
const LIST_BATCH: usize = 256;

/// Entries that were ready together, as batches: each run of entries is one
/// batch, and an error stays where it came, after the entries before it.
fn batches(ready: Vec<Result<Entry>>) -> Vec<Result<Vec<Entry>>> {
    let mut batches = Vec::new();
    let mut held = Vec::new();
    for item in ready {
        match item {
            Ok(entry) => held.push(entry),
            Err(error) => {
                if !held.is_empty() {
                    batches.push(Ok(std::mem::take(&mut held)));
                }
                batches.push(Err(error));
            }
        }
    }
    if !held.is_empty() {
        batches.push(Ok(held));
    }
    batches
}

pub struct Dal {
    remote: String,
    name: String,
    op: Operator,
    mount: Option<PathBuf>,
}

impl Dal {
    /// The provider for `config`. Building an operator can read files, so it
    /// belongs on the blocking pool.
    pub fn open(config: &RemoteConfig) -> Result<Self> {
        let built = options::build(config)?;

        Ok(Self {
            remote: config.id.clone(),
            name: config.name.clone(),
            op: built.op,
            mount: built.mount,
        })
    }

    /// The error for a failed call on `inner`: `kind`, unless the service
    /// couldn't be reached at all.
    fn fault(&self, kind: ErrorKind, inner: &str, error: opendal::Error) -> Error {
        let kind = if is_unreachable(&error) {
            ErrorKind::RemoteUnreachable
        } else {
            kind
        };
        Error::new(kind, error.to_string()).at(self.uri(inner))
    }

    /// The write error for `inner`: [`ErrorKind::Exists`] when the service
    /// refused because something is there, which since OpenDAL 0.60 can come
    /// from the first write or from close as well as from opening.
    fn write_fault(&self, inner: &str, error: opendal::Error) -> Error {
        if is_conflict(&error) {
            occupied(self.uri(inner))
        } else {
            self.fault(ErrorKind::RemoteFailed, inner, error)
        }
    }

    /// Stats `inner`, then its folder form when the plain path isn't found,
    /// with the path that answered. Object stores such as S3, B2 and Swift
    /// keep a folder as a prefix with no object of its own, which only a
    /// path ending in `/` finds; OpenDAL answers that by listing, so a
    /// folder that isn't there is still not found.
    async fn stat_either(&self, inner: &str) -> opendal::Result<(String, Metadata)> {
        let path = object::clean(inner);
        match self.op.stat(&path).await {
            Ok(metadata) => Ok((path, metadata)),
            Err(error) if error.kind() == DalErrorKind::NotFound && !path.is_empty() => {
                let folder = object::folder(inner);
                match self.op.stat(&folder).await {
                    Ok(metadata) => Ok((folder, metadata)),
                    Err(folder_error) => Err(folder_error),
                }
            }
            Err(error) => Err(error),
        }
    }

    async fn extra(&self, inner: &str) -> Option<Extra> {
        let path = self.local_path(inner)?;
        let metadata = tauri::async_runtime::spawn_blocking(move || fs::metadata(path).ok())
            .await
            .ok()
            .flatten()?;
        Some(extra_from_local(&metadata))
    }
}

#[async_trait]
impl Provider for Dal {
    fn uri(&self, inner: &str) -> String {
        uri_for(&self.remote, inner)
    }

    fn caps(&self) -> Caps {
        let capability = self.op.info().capability();

        Caps {
            rename: capability.rename(),
            copy: capability.copy(),
            copy_if_absent: capability.copy_with_if_not_exists(),
            write_if_absent: capability.write_with_if_not_exists(),
            // OpenDAL has no rename that refuses to replace.
            rename_if_absent: false,
        }
    }

    fn local_path(&self, inner: &str) -> Option<PathBuf> {
        under(self.mount.as_deref()?, &object::clean(inner))
    }

    /// Checks the service answers at the remote's top. Since only the top is
    /// asked, a refusal there means the sign-in was refused, and a top that
    /// isn't there means the remote can't be reached.
    async fn check(&self) -> Result<()> {
        // OpenDAL's check takes a missing top for an empty one, as object
        // stores have no folders; a local folder that's gone is offline.
        if let Some(mount) = &self.mount {
            if !tokio::fs::metadata(mount)
                .await
                .is_ok_and(|meta| meta.is_dir())
            {
                return Err(Error::new(
                    ErrorKind::RemoteUnreachable,
                    format!("The folder {} isn't there.", mount.display()),
                )
                .at(remote_root_uri(&self.remote)));
            }
        }
        self.op.check().await.map_err(|error| {
            let kind = match error.kind() {
                DalErrorKind::PermissionDenied => ErrorKind::RemoteLoginRefused,
                DalErrorKind::NotFound => ErrorKind::RemoteUnreachable,
                _ if is_unreachable(&error) => ErrorKind::RemoteUnreachable,
                _ => ErrorKind::RemoteFailed,
            };
            Error::new(
                kind,
                format!("“{}” failed its connection check: {error}", self.name),
            )
            .at(remote_root_uri(&self.remote))
        })
    }

    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        let folder = object::folder(inner);
        let uri = self.uri(inner);
        let fault = move |error: opendal::Error| {
            let kind = match error.kind() {
                DalErrorKind::NotFound => ErrorKind::Missing,
                DalErrorKind::PermissionDenied => ErrorKind::Denied,
                _ if is_unreachable(&error) => ErrorKind::RemoteUnreachable,
                _ => ErrorKind::RemoteFailed,
            };
            Error::new(kind, error.to_string()).at(&uri)
        };
        let mut lister = self
            .op
            .lister(&folder)
            .await
            .map_err(&fault)?
            .map_err(fault.clone())
            .try_filter(move |entry| future::ready(!object::same(entry.path(), &folder)));
        // OpenDAL can return an empty listing for an absent prefix. Check
        // only empty subfolders so a missing match never replaces a pane.
        let first = lister.try_next().await?;
        if first.is_none() && !object::clean(inner).is_empty() {
            let (_, metadata) = self.stat_either(inner).await.map_err(fault)?;
            if !metadata.is_dir() {
                return Err(
                    Error::new(ErrorKind::NotAFolder, "It's a file, not a folder.")
                        .at(self.uri(inner)),
                );
            }
        }
        Ok(stream::iter(first.map(Ok))
            .chain(lister)
            .map_ok(|entry| entry_of(&self.remote, &entry))
            .ready_chunks(LIST_BATCH)
            .flat_map(|ready| stream::iter(batches(ready)))
            .boxed())
    }

    async fn walk(&self, inner: &str) -> Result<Vec<Walked>> {
        let folder = object::folder(inner);
        let entries = self
            .op
            .list_with(&folder)
            .recursive(true)
            .await
            .map_err(|error| self.fault(ErrorKind::RemoteFailed, inner, error))?;

        Ok(entries
            .into_iter()
            .filter(|entry| !object::same(entry.path(), &folder))
            .map(|entry| Walked {
                inner: object::clean(entry.path()),
                kind: kind_of(entry.metadata(), entry.path()),
            })
            .collect())
    }

    async fn stat(&self, inner: &str) -> Result<Stat> {
        self.stat_either(inner)
            .await
            .map(|(path, metadata)| stat_of(&metadata, &path))
            .map_err(|error| self.fault(ErrorKind::RemoteStatFailed, inner, error))
    }

    async fn lookup(&self, inner: &str) -> Result<Option<Stat>> {
        match self.stat_either(inner).await {
            Ok((path, metadata)) => Ok(Some(stat_of(&metadata, &path))),
            Err(error) if error.kind() == DalErrorKind::NotFound => Ok(None),
            Err(error) => Err(self.fault(ErrorKind::RemoteStatFailed, inner, error)),
        }
    }

    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        let (stated, metadata) = self
            .stat_either(inner)
            .await
            .map_err(|error| self.fault(ErrorKind::RemoteStatFailed, inner, error))?;
        let inner = object::clean(inner);
        let extra = self.extra(&inner).await;

        Ok(details_of(
            self.uri(&inner),
            &stated,
            &metadata,
            extra.as_ref(),
        ))
    }

    async fn open_read(&self, inner: &str) -> Result<Box<dyn ReadFile>> {
        let reader = self
            .op
            .reader(&object::clean(inner))
            .await
            .map_err(|error| self.fault(ErrorKind::RemoteFailed, inner, error))?;

        Ok(Box::new(DalReader {
            reader,
            uri: self.uri(inner),
        }))
    }

    async fn open_write(&self, inner: &str, if_absent: bool) -> Result<Box<dyn WriteFile>> {
        let path = object::clean(inner);
        let writer = if if_absent && self.caps().write_if_absent {
            self.op.writer_with(&path).if_not_exists(true).await
        } else {
            self.op.writer(&path).await
        }
        .map_err(|error| self.write_fault(inner, error))?;

        Ok(Box::new(DalWriter {
            writer,
            fault: Box::new({
                let uri = self.uri(inner);
                move |error| {
                    if is_conflict(&error) {
                        occupied(uri.clone())
                    } else {
                        Error::new(ErrorKind::RemoteFailed, error.to_string()).at(&uri)
                    }
                }
            }),
        }))
    }

    async fn create_folder(&self, inner: &str) -> Result<()> {
        self.op
            .create_dir(&object::folder(inner))
            .await
            .map_err(|error| self.fault(ErrorKind::RemoteFailed, inner, error))
    }

    async fn create_new_folder(&self, inner: &str) -> Result<()> {
        if self.lookup(inner).await?.is_some() {
            return Err(occupied(self.uri(inner)));
        }
        self.op
            .create_dir(&object::folder(inner))
            .await
            .map_err(|error| self.write_fault(inner, error))
    }

    async fn create_file(&self, inner: &str) -> Result<()> {
        // Check both forms: on object stores a directory can be a prefix.
        if self.lookup(inner).await?.is_some() {
            return Err(occupied(self.uri(inner)));
        }
        let path = object::clean(inner);
        let write = self.op.write_with(&path, Vec::<u8>::new());
        let write = if self.caps().write_if_absent {
            write.if_not_exists(true)
        } else {
            write
        };
        write
            .await
            .map(|_| ())
            .map_err(|error| self.write_fault(inner, error))
    }

    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.op
            .rename(&object::clean(from), &object::clean(to))
            .await
            .map_err(|error| self.fault(ErrorKind::RemoteFailed, from, error))
    }

    async fn copy_here(&self, from: &str, to: &str, if_absent: bool) -> Result<()> {
        let source = object::clean(from);
        let target = object::clean(to);
        let copied = if if_absent && self.caps().copy_if_absent {
            self.op
                .copy_with(&source, &target)
                .if_not_exists(true)
                .await
        } else {
            self.op.copy(&source, &target).await
        };

        match copied {
            Ok(_) => Ok(()),
            Err(error) if error.kind() == DalErrorKind::Unsupported => {
                Err(self.fault(ErrorKind::Unsupported, from, error))
            }
            Err(error) if is_conflict(&error) => Err(occupied(self.uri(to))),
            Err(error) => Err(self.fault(ErrorKind::RemoteFailed, from, error)),
        }
    }

    async fn delete(&self, inner: &str) -> Result<()> {
        let (stated, metadata) = self
            .stat_either(inner)
            .await
            .map_err(|error| self.fault(ErrorKind::RemoteStatFailed, inner, error))?;
        let path = object::clean(inner);

        if kind_of(&metadata, &stated) == EntryKind::Directory {
            self.op
                .delete_with(&object::folder(inner))
                .recursive(true)
                .await
        } else {
            self.op.delete(&path).await
        }
        .map_err(|error| self.fault(ErrorKind::RemoteDeleteFailed, inner, error))
    }

    async fn remove_file(&self, inner: &str) -> Result<()> {
        self.op
            .delete(&object::clean(inner))
            .await
            .map_err(|error| self.fault(ErrorKind::RemoteDeleteFailed, inner, error))
    }

    async fn chmod(&self, inner: &str, _mode: u32, _recursive: bool) -> Result<()> {
        Err(Error::new(
            ErrorKind::Unsupported,
            "Editing permissions over this storage isn't supported (only local files and SFTP).",
        )
        .at(self.uri(inner)))
    }
}

struct DalReader {
    reader: opendal::Reader,
    uri: String,
}

#[async_trait]
impl ReadFile for DalReader {
    async fn read(&self, range: std::ops::Range<u64>) -> Result<Bytes> {
        self.reader
            .read(range)
            .await
            .map(|buffer| buffer.to_bytes())
            .map_err(|error| Error::new(ErrorKind::RemoteFailed, error.to_string()).at(&self.uri))
    }
}

struct DalWriter {
    writer: opendal::Writer,
    fault: Box<dyn Fn(opendal::Error) -> Error + Send>,
}

#[async_trait]
impl WriteFile for DalWriter {
    async fn write(&mut self, bytes: Bytes) -> Result<()> {
        self.writer.write(bytes).await.map_err(&self.fault)
    }

    async fn close(&mut self) -> Result<u64> {
        self.writer
            .close()
            .await
            .map(|metadata| metadata.content_length())
            .map_err(&self.fault)
    }

    async fn abort(&mut self) {
        let _ = self.writer.abort().await;
    }
}

/// Whether `error` came from not reaching the service at all: a connection
/// refused, reset or timed out, or a name that didn't resolve.
fn is_unreachable(error: &opendal::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(error);
    while let Some(cause) = source {
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            use std::io::ErrorKind as Io;
            if matches!(
                io.kind(),
                Io::ConnectionRefused
                    | Io::ConnectionReset
                    | Io::ConnectionAborted
                    | Io::NotConnected
                    | Io::HostUnreachable
                    | Io::NetworkUnreachable
                    | Io::NetworkDown
                    | Io::AddrNotAvailable
                    | Io::TimedOut
            ) {
                return true;
            }
        }
        let text = cause.to_string().to_ascii_lowercase();
        if text.contains("dns error") || text.contains("failed to lookup address") {
            return true;
        }
        source = cause.source();
    }
    false
}

/// Whether OpenDAL refused a write or copy because something is already at
/// the destination: a failed `if_not_exists`, or a conflict the service
/// reported.
fn is_conflict(error: &opendal::Error) -> bool {
    matches!(
        error.kind(),
        DalErrorKind::AlreadyExists | DalErrorKind::ConditionNotMatch | DalErrorKind::Conflict
    )
}

/// What an item is. A service that can't say (GDrive Docs, Dropbox files
/// without a size) reports an unknown mode: a path ending in `/` is a folder
/// then, and anything else a file of unknown size.
fn kind_of(metadata: &Metadata, path: &str) -> EntryKind {
    match metadata.mode() {
        EntryMode::DIR => EntryKind::Directory,
        EntryMode::FILE => EntryKind::File,
        EntryMode::Unknown if path.ends_with('/') => EntryKind::Directory,
        EntryMode::Unknown => EntryKind::File,
    }
}

fn stat_of(metadata: &Metadata, path: &str) -> Stat {
    Stat {
        kind: kind_of(metadata, path),
        size: metadata.content_length(),
        modified_at: modified_of(metadata),
    }
}

fn modified_of(metadata: &Metadata) -> Option<u64> {
    metadata
        .last_modified()
        .and_then(|modified| seconds(modified.into()))
}

pub(super) fn seconds(time: SystemTime) -> Option<u64> {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs())
}

fn entry_of(remote: &str, entry: &opendal::Entry) -> Entry {
    let metadata = entry.metadata();
    let name = object::leaf(entry.path());

    Entry {
        is_hidden: name.starts_with('.'),
        name,
        path: uri_for(remote, &object::clean(entry.path())),
        kind: kind_of(metadata, entry.path()),
        size: metadata.is_file().then_some(metadata.content_length()),
        modified_at: modified_of(metadata),
        is_symlink: false,
        is_readonly: false,
        tag_color: None,
        error: None,
    }
}

fn details_of(
    uri: String,
    inner: &str,
    metadata: &Metadata,
    extra: Option<&Extra>,
) -> EntryDetails {
    EntryDetails {
        path: uri,
        kind: kind_of(metadata, inner),
        size: metadata.is_file().then_some(metadata.content_length()),
        modified_at: modified_of(metadata),
        created_at: extra.and_then(|extra| extra.created_at),
        accessed_at: extra.and_then(|extra| extra.accessed_at),
        is_hidden: object::leaf(inner).starts_with('.'),
        is_symlink: false,
        is_readonly: extra.and_then(|extra| extra.is_readonly).unwrap_or(false),
        permissions: extra.and_then(|extra| extra.permissions.clone()),
    }
}

fn extra_from_local(metadata: &fs::Metadata) -> Extra {
    Extra {
        created_at: metadata.created().ok().and_then(seconds),
        accessed_at: metadata.accessed().ok().and_then(seconds),
        is_readonly: Some(metadata.permissions().readonly()),
        permissions: perms_of(metadata),
    }
}

/// `inner` under the local folder `root`, unless it would climb out of it.
fn under(root: &Path, inner: &str) -> Option<PathBuf> {
    let mut path = root.to_path_buf();

    for component in Path::new(inner).components() {
        match component {
            Component::Normal(segment) => path.push(segment),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }

    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str) -> Entry {
        Entry {
            name: name.to_string(),
            path: name.to_string(),
            kind: EntryKind::File,
            size: None,
            modified_at: None,
            is_hidden: false,
            is_symlink: false,
            is_readonly: false,
            tag_color: None,
            error: None,
        }
    }

    fn memory() -> Dal {
        Dal::open(&RemoteConfig {
            id: "store".to_string(),
            name: "Store".to_string(),
            scheme: "memory".to_string(),
            root: None,
            options: Default::default(),
        })
        .expect("a memory store")
    }

    #[test]
    fn a_folder_kept_only_as_a_prefix_stats_as_a_folder() {
        tauri::async_runtime::block_on(async {
            let store = memory();
            store
                .op
                .write("photos/a.txt", "a")
                .await
                .expect("write a file in a prefix");
            // Like S3, the store has no object for the folder itself.
            assert_eq!(
                store
                    .op
                    .stat("photos")
                    .await
                    .expect_err("no folder object")
                    .kind(),
                DalErrorKind::NotFound
            );

            assert_eq!(
                store.stat("photos").await.expect("stat").kind,
                EntryKind::Directory
            );
            assert_eq!(
                store
                    .lookup("/photos")
                    .await
                    .expect("lookup")
                    .map(|stat| stat.kind),
                Some(EntryKind::Directory)
            );
            assert_eq!(
                store.details("photos").await.expect("details").kind,
                EntryKind::Directory
            );
            assert!(store.lookup("nothing").await.expect("lookup").is_none());
            assert_eq!(
                store
                    .lookup("photos/a.txt")
                    .await
                    .expect("lookup")
                    .map(|stat| stat.kind),
                Some(EntryKind::File)
            );

            store.delete("photos").await.expect("delete the folder");
            assert!(store
                .lookup("photos/a.txt")
                .await
                .expect("lookup")
                .is_none());
        });
    }

    #[test]
    fn an_item_of_unknown_kind_is_a_folder_only_by_its_slash() {
        let unknown = opendal::MetadataBuilder::unknown().build();
        assert_eq!(kind_of(&unknown, "docs/"), EntryKind::Directory);
        assert_eq!(kind_of(&unknown, "docs/plan"), EntryKind::File);
        assert_eq!(
            kind_of(&opendal::MetadataBuilder::dir().build(), "docs"),
            EntryKind::Directory
        );
    }

    #[test]
    fn entries_ready_together_keep_their_place_around_an_error() {
        let ready = vec![
            Ok(entry("a")),
            Ok(entry("b")),
            Err(Error::new(ErrorKind::RemoteFailed, "lost")),
            Ok(entry("c")),
        ];
        let batches = batches(ready);
        assert_eq!(batches.len(), 3);
        let names = |batch: &Result<Vec<Entry>>| -> Vec<String> {
            batch
                .as_ref()
                .map(|batch| batch.iter().map(|entry| entry.name.clone()).collect())
                .unwrap_or_default()
        };
        assert_eq!(names(&batches[0]), ["a", "b"]);
        assert!(batches[1].is_err());
        assert_eq!(names(&batches[2]), ["c"]);
        assert!(super::batches(Vec::new()).is_empty());
    }
}
