//! Reading what `find -printf` and `stat -c` print as root: NUL-separated
//! fields, turned into entries and item details.

use std::num::ParseIntError;
use std::path::Path;

use crate::backend::local::Mode;
use crate::error::{Error, ErrorKind, Result};
use crate::model::{Entry, EntryDetails, EntryKind};

/// What `find` prints per item: name, path, type, target type, size,
/// modified time, mode, owner and group.
pub(super) const LIST_FORMAT: &str = "%f\\0%p\\0%y\\0%Y\\0%s\\0%T@\\0%m\\0%u\\0%g\\0";
const LIST_FIELDS: usize = 9;

/// What `stat` prints: type, size, modified, birth and accessed times, mode,
/// owner and group names, and their ids.
pub(super) const STAT_FORMAT: &str = "%F\\0%s\\0%Y\\0%W\\0%X\\0%a\\0%U\\0%G\\0%u\\0%g\\0";

/// The fields between NULs, each ended by one; an empty field, such as a
/// blank group name, is kept so the fields after it stay in place.
fn fields(stdout: &[u8]) -> Vec<&[u8]> {
    if stdout.is_empty() {
        return Vec::new();
    }
    stdout
        .strip_suffix(&[0])
        .unwrap_or(stdout)
        .split(|byte| *byte == 0)
        .collect()
}

pub(super) fn nul_split(stdout: &[u8]) -> Vec<String> {
    fields(stdout)
        .into_iter()
        .map(|field| String::from_utf8_lossy(field).into_owned())
        .collect()
}

/// The unsigned integer types a field is read as.
pub(super) trait Unsigned: Sized {
    fn from_radix(text: &str, radix: u32) -> Result<Self, ParseIntError>;
}

impl Unsigned for u32 {
    fn from_radix(text: &str, radix: u32) -> Result<Self, ParseIntError> {
        Self::from_str_radix(text, radix)
    }
}

impl Unsigned for u64 {
    fn from_radix(text: &str, radix: u32) -> Result<Self, ParseIntError> {
        Self::from_str_radix(text, radix)
    }
}

/// Reads a trimmed field in `radix`; a field that doesn't fit is
/// [`ErrorKind::SudoOutput`], worded "{failure}: …".
fn number<T: Unsigned>(text: &str, radix: u32, failure: &str) -> Result<T> {
    T::from_radix(text.trim(), radix)
        .map_err(|error| Error::new(ErrorKind::SudoOutput, format!("{failure}: {error}")))
}

/// A decimal field.
pub(super) fn whole<T: Unsigned>(text: &str) -> Result<T> {
    number(text, 10, "Unable to parse numeric sudo output")
}

/// An octal mode field.
pub(super) fn mode(text: &str) -> Result<u32> {
    number(text, 8, "Unable to parse sudo permissions")
}

/// The whole seconds of a time field, which may carry a fraction.
pub(super) fn timestamp(text: &str) -> Option<u64> {
    let text = text.trim();
    let seconds = text.split_once('.').map_or(text, |(seconds, _)| seconds);
    seconds.parse().ok()
}

/// A birth time field, where 0 means the filesystem doesn't record one.
pub(super) fn birth_time(text: &str) -> Option<u64> {
    timestamp(text).filter(|seconds| *seconds != 0)
}

/// A user or group name field; empty or `UNKNOWN` is none.
fn known_name(text: &str) -> Option<String> {
    let name = text.trim();
    (!name.is_empty() && name != "UNKNOWN").then(|| name.to_string())
}

/// The kind `find` reports: `%y`, or for a symlink its target's `%Y` when
/// that is a folder or a file.
pub(super) fn find_kind(own: &str, target: &str) -> EntryKind {
    let shown = match (own, target) {
        ("l", "d" | "f") => target,
        _ => own,
    };

    match shown {
        "d" => EntryKind::Directory,
        "f" => EntryKind::File,
        "l" => EntryKind::Symlink,
        _ => EntryKind::Other,
    }
}

/// The kind `stat`'s `%F` names, matched by substring ignoring case.
pub(super) fn stat_kind(name: &str) -> EntryKind {
    let name = name.to_lowercase();

    if name.contains("directory") {
        EntryKind::Directory
    } else if name.contains("regular") {
        EntryKind::File
    } else if name.contains("symbolic link") {
        EntryKind::Symlink
    } else {
        EntryKind::Other
    }
}

/// The entries `find` printed with [`LIST_FORMAT`], in the order it printed
/// them.
pub(super) fn listing(stdout: &[u8]) -> Result<Vec<Entry>> {
    let fields = fields(stdout);

    if fields.is_empty() {
        return Ok(Vec::new());
    }

    let (rows, rest) = fields.as_chunks::<LIST_FIELDS>();
    if !rest.is_empty() {
        return Err(unreadable_listing());
    }

    // Keep record boundaries even when a filename cannot cross the UI boundary.
    let entries = rows
        .iter()
        .filter(|row| std::str::from_utf8(row[0]).is_ok() && std::str::from_utf8(row[1]).is_ok())
        .map(|row| listed(&row.map(|field| std::str::from_utf8(field).unwrap_or_default())))
        .collect::<Result<Vec<_>>>()?;
    if entries.is_empty() {
        return Err(crate::backend::unsupported_names());
    }
    Ok(entries)
}

fn unreadable_listing() -> Error {
    Error::new(
        ErrorKind::SudoOutput,
        "Unable to parse elevated directory listing.",
    )
}

fn listed(row: &[&str; LIST_FIELDS]) -> Result<Entry> {
    let &[name, path, own_type, target_type, size, modified, mode_field, _, _] = row;
    let kind = find_kind(own_type, target_type);
    let bits = mode(mode_field)?;

    Ok(Entry {
        name: name.to_string(),
        path: path.to_string(),
        kind,
        size: match kind {
            EntryKind::File => Some(whole(size)?),
            _ => None,
        },
        modified_at: timestamp(modified),
        is_hidden: name.starts_with('.'),
        is_symlink: own_type == "l",
        is_readonly: Mode(bits).read_only(),
        tag_color: None,
        error: None,
    })
}

/// One item as `stat` printed it with [`STAT_FORMAT`].
#[derive(Clone)]
pub(super) struct Stat {
    pub(super) kind: EntryKind,
    pub(super) size: u64,
    pub(super) modified_at: Option<u64>,
    pub(super) created_at: Option<u64>,
    pub(super) accessed_at: Option<u64>,
    pub(super) mode: u32,
    pub(super) owner_name: Option<String>,
    pub(super) group_name: Option<String>,
    pub(super) uid: Option<u32>,
    pub(super) gid: Option<u32>,
}

impl Stat {
    pub(super) fn parse(stdout: &[u8]) -> Result<Self> {
        let fields = nul_split(stdout);
        let [kind, size, modified, born, accessed, mode_field, owner, group, uid, gid] =
            fields.as_slice()
        else {
            return Err(Error::new(
                ErrorKind::SudoOutput,
                "Unable to parse elevated file metadata.",
            ));
        };
        let bits = mode(mode_field)?;

        Ok(Self {
            kind: stat_kind(kind),
            size: whole(size)?,
            modified_at: whole(modified).ok(),
            created_at: birth_time(born),
            accessed_at: whole(accessed).ok(),
            mode: bits,
            owner_name: known_name(owner),
            group_name: known_name(group),
            uid: whole(uid).ok(),
            gid: whole(gid).ok(),
        })
    }

    /// The details of the item at `path`, which this describes.
    pub(super) fn details(self, path: &Path, is_symlink: bool) -> EntryDetails {
        let mode = Mode(self.mode);
        let is_hidden = path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with('.'));

        EntryDetails {
            path: path.to_string_lossy().into_owned(),
            kind: self.kind,
            size: (self.kind == EntryKind::File).then_some(self.size),
            modified_at: self.modified_at,
            created_at: self.created_at,
            accessed_at: self.accessed_at,
            is_hidden,
            is_symlink,
            is_readonly: mode.read_only(),
            permissions: Some(mode.perms(self.uid, self.gid, self.owner_name, self.group_name)),
        }
    }
}
