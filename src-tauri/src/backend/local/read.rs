//! Reading local items: a folder's listing, one item's details, and the
//! entry each item becomes.

use std::fs;
use std::io;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use super::perms_of;
use crate::backend::sort_listing;
use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails, EntryKind};

/// An item as a listing shows it: a symlink's target when that can be read,
/// else the item itself.
struct Shown {
    metadata: fs::Metadata,
    is_symlink: bool,
}

impl Shown {
    fn read(path: &Path) -> Result<Self> {
        let own = fs::symlink_metadata(path)
            .map_err(|error| Error::io("Unable to read file metadata", path, error))?;
        let is_symlink = own.file_type().is_symlink();
        let metadata = if is_symlink {
            fs::metadata(path).unwrap_or(own)
        } else {
            own
        };

        Ok(Self {
            metadata,
            is_symlink,
        })
    }

    /// A folder or a file by what is shown; a symlink only when its target
    /// can't be read.
    fn kind(&self) -> EntryKind {
        if self.metadata.is_dir() {
            EntryKind::Directory
        } else if self.metadata.is_file() {
            EntryKind::File
        } else if self.is_symlink {
            EntryKind::Symlink
        } else {
            EntryKind::Other
        }
    }

    fn entry(&self, path: &Path) -> Entry {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();

        Entry {
            is_hidden: name.starts_with('.'),
            name,
            path: path.to_string_lossy().into_owned(),
            kind: self.kind(),
            size: self.metadata.is_file().then_some(self.metadata.len()),
            modified_at: seconds(self.metadata.modified()),
            is_symlink: self.is_symlink,
            is_readonly: self.metadata.permissions().readonly(),
            tag_color: None,
            error: None,
        }
    }
}

/// The entry `path` lists as.
pub(super) fn entry_at(path: &Path) -> Result<Entry> {
    Ok(Shown::read(path)?.entry(path))
}

/// The sorted entries of `folder`. An entry that can't be read (a dead FUSE
/// mount, a permission error) still lists, carrying its error, so it doesn't
/// blank the whole folder.
pub(super) fn list(folder: &Path) -> Result<Vec<Entry>> {
    let metadata = fs::metadata(folder)
        .map_err(|error| Error::io("Unable to read directory metadata", folder, error))?;

    if !metadata.is_dir() {
        return Err(
            Error::new(ErrorKind::NotAFolder, "Path is not a directory.")
                .at(folder.to_string_lossy()),
        );
    }

    let children = fs::read_dir(folder)
        .map_err(|error| Error::io("Unable to list directory", folder, error))?;
    let mut entries = children
        .flatten()
        .map(|child| entry_at(&child.path()).unwrap_or_else(|error| unreadable(&child, error)))
        .collect::<Vec<_>>();

    sort_listing(&mut entries);
    Ok(entries)
}

/// Everything known about `path`, a symlink described by its target when
/// that can be read.
pub(super) fn details(path: &Path) -> Result<EntryDetails> {
    let shown = Shown::read(path)?;
    let entry = shown.entry(path);

    Ok(EntryDetails {
        path: entry.path,
        kind: entry.kind,
        size: entry.size,
        modified_at: entry.modified_at,
        created_at: seconds(shown.metadata.created()),
        accessed_at: seconds(shown.metadata.accessed()),
        is_hidden: entry.is_hidden,
        is_symlink: entry.is_symlink,
        is_readonly: entry.is_readonly,
        permissions: perms_of(&shown.metadata),
    })
}

/// An entry whose metadata couldn't be read. Its kind comes from the folder
/// listing itself, which needs no stat of the item.
fn unreadable(child: &fs::DirEntry, error: Error) -> Entry {
    let file_type = child.file_type().ok();
    let kind = match file_type {
        Some(kind) if kind.is_dir() => EntryKind::Directory,
        Some(kind) if kind.is_file() => EntryKind::File,
        Some(kind) if kind.is_symlink() => EntryKind::Symlink,
        _ => EntryKind::Other,
    };
    let name = child.file_name().to_string_lossy().into_owned();

    Entry {
        is_hidden: name.starts_with('.'),
        name,
        path: child.path().to_string_lossy().into_owned(),
        kind,
        size: None,
        modified_at: None,
        is_symlink: file_type.is_some_and(|kind| kind.is_symlink()),
        is_readonly: true,
        tag_color: None,
        error: Some(error.message),
    }
}

/// Whole seconds since the epoch, when the time is known and not before it.
pub(super) fn seconds(time: io::Result<SystemTime>) -> Option<u64> {
    let since = time.ok()?.duration_since(UNIX_EPOCH).ok()?;
    Some(since.as_secs())
}
