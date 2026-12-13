//! Browsing inside an archive: a folder's children and one entry's details.
//! A folder the archive only implies, by the paths of entries inside it,
//! counts as much as one it stores.

use std::collections::btree_map::{BTreeMap, Entry as Slot};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::entry::{self, Info};
use super::error;
use super::read::{self, visit, Flow, Scope};
use super::{uri, ArchiveRef, PackFormat};
use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails, EntryKind};

/// The format of `file`, which must be an archive file that can be browsed.
pub(super) fn browsable(file: &Path) -> Result<PackFormat> {
    let metadata = fs::metadata(file)
        .map_err(|error| Error::io("Unable to read archive metadata", file, error))?;

    if !metadata.is_file() {
        return Err(Error::new(
            ErrorKind::NotAFile,
            "Archive browsing requires a regular archive file.",
        )
        .at(file.to_string_lossy().into_owned()));
    }

    PackFormat::from_path(file).ok_or_else(|| error::not_browsable(file))
}

/// The children of `at`, found by reading the whole archive. Setting `stop`
/// gives the read up at the next item.
pub(super) fn list(at: &ArchiveRef, stop: &AtomicBool) -> Result<Vec<Entry>> {
    let format = browsable(at.file())?;
    let mut children = Children {
        parent: at.inner(),
        file_mtime: entry::file_mtime(at.file()),
        by_name: BTreeMap::new(),
    };

    read::open(at.file(), format, Scope::Entry)?.scan(&mut visit(|item, _| {
        if stop.load(Ordering::Relaxed) {
            return Err(Error::new(ErrorKind::Cancelled, "The listing was stopped.").at(at.uri()));
        }
        if let Some(info) = item.listed()? {
            children.place(info);
        }
        Ok(Flow::Continue(()))
    }))?;

    Ok(children.into_entries(at.file()))
}

pub(super) fn details(at: &ArchiveRef) -> Result<EntryDetails> {
    browsable(at.file())?;

    let (info, is_hidden) = if at.inner().is_empty() {
        let root = Info {
            path: String::new(),
            kind: EntryKind::Directory,
            size: None,
            modified_at: entry::file_mtime(at.file()),
            is_symlink: false,
        };
        (root, false)
    } else {
        let info = find(at)?.ok_or_else(|| error::missing(at))?;
        let is_hidden = entry::leaf(&info.path).starts_with('.');
        (info, is_hidden)
    };

    Ok(EntryDetails {
        path: uri::compose(at.file(), &info.path),
        kind: info.kind,
        size: info.size,
        modified_at: info.modified_at,
        created_at: None,
        accessed_at: None,
        is_hidden,
        is_symlink: info.is_symlink,
        is_readonly: true,
        permissions: None,
    })
}

/// See [`ArchiveRef::measure`].
pub(super) fn measure(at: &ArchiveRef) -> Result<(u64, u64)> {
    let format = browsable(at.file())?;
    let mut bytes = 0_u64;
    let mut paths = std::collections::HashSet::new();

    read::open(at.file(), format, Scope::Entry)?.scan(&mut visit(|item, _| {
        let Some(info) = item.listed()? else {
            return Ok(Flow::Continue(()));
        };
        if info.path != at.inner() && !entry::lies_under(&info.path, at.inner()) {
            return Ok(Flow::Continue(()));
        }
        if info.kind == EntryKind::File {
            bytes = bytes.saturating_add(info.size.unwrap_or(0));
        }

        // The entry, then each folder up to the one chosen. A path already
        // counted had its folders counted with it.
        let mut path = info.path.as_str();
        while paths.insert(path.to_string()) && path != at.inner() {
            match path.rsplit_once('/') {
                Some((parent, _)) => path = parent,
                None => break,
            }
        }
        Ok(Flow::Continue(()))
    }))?;

    Ok((bytes, paths.len() as u64))
}

/// The entry `at` names: the one stored under its path, or else a folder its
/// path implies, dated by the first entry inside that has a date. `None`
/// when there is neither, or the file isn't named as an archive.
pub(super) fn find(at: &ArchiveRef) -> Result<Option<Info>> {
    let Some(format) = PackFormat::from_path(at.file()) else {
        return Ok(None);
    };
    let mut stored = None;
    let mut implied: Option<Info> = None;

    read::open(at.file(), format, Scope::Entry)?.scan(&mut visit(|item, _| {
        let Some(info) = item.listed()? else {
            return Ok(Flow::Continue(()));
        };

        if info.path == at.inner() {
            stored = Some(info);
            return Ok(Flow::Break(()));
        }

        if entry::lies_under(&info.path, at.inner()) {
            let modified_at = implied
                .as_ref()
                .and_then(|folder| folder.modified_at)
                .or(info.modified_at);
            implied = Some(Info {
                path: at.inner().to_string(),
                kind: EntryKind::Directory,
                size: None,
                modified_at,
                is_symlink: false,
            });
        }

        Ok(Flow::Continue(()))
    }))?;

    Ok(stored.or(implied))
}

/// The children of one folder inside an archive, by name.
struct Children<'a> {
    parent: &'a str,
    /// The archive file's own date, for children without one.
    file_mtime: Option<u64>,
    by_name: BTreeMap<String, Info>,
}

impl Children<'_> {
    /// Notes the entry if it is a child of the folder, or lies deeper inside
    /// one, which makes that child a folder. A folder wins over another
    /// kind under the same name; otherwise the first entry stays.
    fn place(&mut self, info: Info) {
        let Some((name, path, deeper)) = child_toward(self.parent, &info.path) else {
            return;
        };
        let kind = if deeper {
            EntryKind::Directory
        } else {
            info.kind
        };
        let child = Info {
            path,
            kind,
            size: info.size.filter(|_| kind == EntryKind::File),
            modified_at: info.modified_at.or(self.file_mtime),
            is_symlink: !deeper && info.is_symlink,
        };

        match self.by_name.entry(name.to_string()) {
            Slot::Vacant(slot) => {
                slot.insert(child);
            }
            Slot::Occupied(mut slot) => {
                let held = slot.get_mut();

                if held.kind == EntryKind::Directory {
                    held.modified_at = held.modified_at.or(child.modified_at);
                } else if child.kind == EntryKind::Directory {
                    *held = child;
                }
            }
        }
    }

    fn into_entries(self, file: &Path) -> Vec<Entry> {
        self.by_name
            .into_iter()
            .map(|(name, child)| Entry {
                is_hidden: name.starts_with('.'),
                path: uri::compose(file, &child.path),
                name,
                kind: child.kind,
                size: child.size,
                modified_at: child.modified_at,
                is_symlink: child.is_symlink,
                is_readonly: true,
                tag_color: None,
                error: None,
            })
            .collect()
    }
}

/// The child of `parent` on the way to `path`: its name, its inner path, and
/// whether `path` lies deeper inside it.
fn child_toward<'p>(parent: &str, path: &'p str) -> Option<(&'p str, String, bool)> {
    let relative = if parent.is_empty() {
        path
    } else if path == parent {
        return None;
    } else {
        path.strip_prefix(parent)?.strip_prefix('/')?
    };
    let (name, rest) = relative.split_once('/').unwrap_or((relative, ""));

    if name.is_empty() {
        return None;
    }

    let child = if parent.is_empty() {
        name.to_string()
    } else {
        format!("{parent}/{name}")
    };

    Some((name, child, !rest.is_empty()))
}
