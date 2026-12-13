//! The kernel's mount table, `/proc/self/mountinfo`: what is mounted where,
//! with its escapes decoded, and how mount sources name their devices.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::error::{Error, Result};

const MOUNTINFO: &str = "/proc/self/mountinfo";

/// One mounted filesystem. A mountinfo line reads
/// `id parent major:minor root POINT options [optional…] - FSTYPE SOURCE superopts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
    pub point: String,
    pub fs_type: String,
    /// Absent when the line ends before it.
    pub source: Option<String>,
}

impl Mount {
    /// Reads one line: `None` without a mount point, a `-` after it, or a
    /// filesystem type.
    pub fn parse(line: &str) -> Option<Self> {
        let fields: Vec<&str> = line.split(' ').collect();
        let point = fields.get(4)?;
        let separator = 5 + fields.get(5..)?.iter().position(|field| *field == "-")?;
        let fs_type = fields.get(separator + 1)?;
        let source = fields
            .get(separator + 2)
            .filter(|source| !source.is_empty())
            .map(|source| decode(source));

        Some(Self {
            point: decode(point),
            fs_type: (*fs_type).to_string(),
            source,
        })
    }

    /// The device mounted here: a `/dev/` source, without any subvolume
    /// suffix.
    pub fn device(&self) -> Option<String> {
        self.source
            .as_deref()
            .filter(|source| source.starts_with("/dev/"))
            .map(without_subvolume)
    }

    /// Kernel and runtime filesystems that are never drives.
    pub fn is_pseudo(&self) -> bool {
        matches!(
            self.fs_type.as_str(),
            "autofs"
                | "bpf"
                | "cgroup"
                | "cgroup2"
                | "configfs"
                | "debugfs"
                | "devpts"
                | "devtmpfs"
                | "efivarfs"
                | "fusectl"
                | "mqueue"
                | "overlay"
                | "proc"
                | "pstore"
                | "securityfs"
                | "squashfs"
                | "sysfs"
                | "tmpfs"
                | "tracefs"
        )
    }
}

/// Every mount, in the table's order.
pub struct MountTable(Vec<Mount>);

impl MountTable {
    /// The running system's table, or `None` where there is none.
    pub fn read() -> Result<Option<Self>> {
        match std::fs::read_to_string(MOUNTINFO) {
            Ok(text) => Ok(Some(Self::parse(&text))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(Error::io("Read mount table", Path::new(MOUNTINFO), error)),
        }
    }

    /// Reads `text`, skipping lines that aren't mounts.
    pub fn parse(text: &str) -> Self {
        Self(text.lines().filter_map(Mount::parse).collect())
    }

    pub fn iter(&self) -> impl Iterator<Item = &Mount> {
        self.0.iter()
    }

    /// Where each device is mounted, keyed by its path and by its canonical
    /// path. A later mount of the same device wins.
    pub fn points_by_device(&self) -> HashMap<String, String> {
        let mut points = HashMap::new();

        for mount in self.iter() {
            let Some(device) = mount.device() else {
                continue;
            };

            points.insert(canonical_device(&device), mount.point.clone());
            points.insert(device, mount.point.clone());
        }

        points
    }

    /// Each distinct `(device, mount point)` whose device is one of
    /// `devices`, in table order.
    pub fn mounts_of(&self, devices: &[String]) -> Vec<(String, String)> {
        let mut seen = HashSet::new();

        self.iter()
            .filter_map(|mount| Some((mount.device()?, mount.point.clone())))
            .filter(|(device, _)| devices.iter().any(|other| same_device(device, other)))
            .filter(|pair| seen.insert(pair.clone()))
            .collect()
    }

    /// The source of the mount whose point is the longest whole-component
    /// prefix of `target`. Of two mounts on one point, the later, on top,
    /// is the one in effect.
    pub fn source_under(&self, target: &Path) -> Option<String> {
        let target = target.to_string_lossy();
        let mut best: Option<(usize, &str)> = None;

        for mount in self.iter() {
            let Some(source) = mount.source.as_deref() else {
                continue;
            };

            if is_under(&target, &mount.point)
                && best.is_none_or(|(length, _)| mount.point.len() >= length)
            {
                best = Some((mount.point.len(), source));
            }
        }

        best.map(|(_, source)| source.to_string())
    }
}

/// Whether `path` is `point` or inside it.
fn is_under(path: &str, point: &str) -> bool {
    if point == "/" {
        return path.starts_with('/');
    }

    path.strip_prefix(point)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// A mount source without the `[/subvolume]` suffix btrfs adds.
pub fn without_subvolume(source: &str) -> String {
    source
        .split_once('[')
        .map_or(source, |(device, _)| device)
        .to_string()
}

/// The device path with its symlinks resolved, or as given when it can't be.
pub fn canonical_device(device: &str) -> String {
    std::fs::canonicalize(device)
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|_| device.to_string())
}

/// Whether two device paths name the same device, ignoring subvolume
/// suffixes and symlinks.
pub fn same_device(left: &str, right: &str) -> bool {
    let left = without_subvolume(left);
    let right = without_subvolume(right);

    left == right || canonical_device(&left) == canonical_device(&right)
}

/// Whether a mount point is somewhere a user expects drives:
/// `/run/media/<user>/<volume>`, `/media/<volume>` or `/mnt/<volume>`.
pub fn is_user_visible(path: &Path) -> bool {
    let parts: Vec<&str> = path
        .components()
        .filter_map(|component| component.as_os_str().to_str())
        .filter(|part| !part.is_empty() && *part != "/")
        .collect();

    matches!(
        parts.as_slice(),
        ["run", "media", _, _, ..] | ["media", _, ..] | ["mnt", _, ..]
    )
}

/// Decodes the `\ooo` octal escapes mountinfo writes for space, tab, newline
/// and backslash. An escape that isn't three octal digits worth a byte stays
/// as written; decoded bytes that aren't UTF-8 become U+FFFD.
pub fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut rest = bytes;

    while let Some((&first, tail)) = rest.split_first() {
        if let Some(byte) = (first == b'\\')
            .then(|| tail.get(..3).and_then(octal))
            .flatten()
        {
            decoded.push(byte);
            rest = &tail[3..];
        } else {
            decoded.push(first);
            rest = tail;
        }
    }

    String::from_utf8_lossy(&decoded).into_owned()
}

/// Three octal digits as a byte, if they fit in one.
fn octal(digits: &[u8]) -> Option<u8> {
    let value = digits.iter().try_fold(0_u16, |value, digit| {
        (b'0'..=b'7')
            .contains(digit)
            .then(|| value * 8 + u16::from(digit - b'0'))
    })?;

    u8::try_from(value).ok()
}

#[cfg(test)]
mod tests;
