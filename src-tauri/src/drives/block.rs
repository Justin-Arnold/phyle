//! Block devices as sysfs and udev describe them: whether one is USB,
//! removable or encrypted, its size, partitions and holders, and udev's
//! properties for it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::mountinfo;

const SYS_BLOCK: &str = "/sys/class/block";
const UDEV_DATA: &str = "/run/udev/data";

/// A block device, by its kernel name (`sdb1`, `nvme0n1p2`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub name: String,
}

impl Block {
    pub fn named(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }

    /// The device a `/dev/…` path names: its last component.
    pub fn of(device: &str) -> Option<Self> {
        Path::new(device)
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(Self::named)
    }

    pub fn dev_path(&self) -> String {
        format!("/dev/{}", self.name)
    }

    pub fn sys_path(&self) -> PathBuf {
        Path::new(SYS_BLOCK).join(&self.name)
    }

    /// Loop, RAM, zram and device-mapper devices, which are never drives.
    pub fn is_virtual(&self) -> bool {
        ["loop", "ram", "zram", "dm-"]
            .iter()
            .any(|prefix| self.name.starts_with(prefix))
    }

    pub fn udev(&self) -> Udev {
        Udev::read(self)
    }

    /// On a USB bus, by udev's account or by where sysfs places it.
    pub fn is_usb(&self) -> bool {
        self.udev().is_usb()
            || std::fs::canonicalize(self.sys_path())
                .is_ok_and(|path| path.to_string_lossy().contains("/usb"))
    }

    /// Whether the kernel flags the device removable.
    pub fn is_removable(&self) -> bool {
        !self.name.is_empty()
            && std::fs::read_to_string(self.sys_path().join("removable"))
                .is_ok_and(|value| value.trim() == "1")
    }

    pub fn is_encrypted(&self) -> bool {
        self.udev().is_encrypted()
    }

    /// Size in bytes, from the 512-byte sector count.
    pub fn size(&self) -> Option<u64> {
        let sectors = std::fs::read_to_string(self.sys_path().join("size"))
            .ok()?
            .trim()
            .parse::<u64>()
            .ok()?;

        Some(sectors.saturating_mul(512))
    }

    /// Whether the device holds partitions or device-mapper children.
    pub fn has_children(&self) -> bool {
        let Ok(entries) = std::fs::read_dir(self.sys_path()) else {
            return false;
        };

        entries.filter_map(Result::ok).any(|entry| {
            entry.file_name().to_str().is_some_and(|name| {
                entry.path().join("partition").exists() || name.starts_with("dm-")
            })
        })
    }

    /// The devices built on this one, such as an unlocked LUKS volume's
    /// cleartext device, as sorted `/dev/` paths.
    pub fn holders(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.sys_path().join("holders")) else {
            return Vec::new();
        };

        let mut holders = entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .map(|name| format!("/dev/{name}"))
            .collect::<Vec<_>>();
        holders.sort();
        holders
    }

    /// The whole disk a partition is on, or the device itself when it isn't
    /// a partition. `None` when sysfs doesn't know it.
    pub fn disk(&self) -> Option<Block> {
        let sys_path = std::fs::canonicalize(self.sys_path()).ok()?;

        if !sys_path.join("partition").exists() {
            return Some(self.clone());
        }

        sys_path
            .parent()
            .and_then(|path| path.file_name())
            .and_then(|name| name.to_str())
            .filter(|name| !name.is_empty())
            .map(Self::named)
    }

    /// The partitions of this disk, as `/dev/` paths.
    fn partitions(&self) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.sys_path()) else {
            return Vec::new();
        };

        entries
            .filter_map(Result::ok)
            .filter(|entry| entry.path().join("partition").exists())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .map(|name| format!("/dev/{name}"))
            .collect()
    }

    /// The name, then the name without a trailing partition number (and a
    /// `p` before it), sorted: `nvme0n1p2` gives `nvme0n1` and `nvme0n1p2`.
    pub fn with_disk_name(&self) -> Vec<String> {
        let mut names = vec![self.name.clone()];
        let base = self
            .name
            .trim_end_matches(|character: char| character.is_ascii_digit());

        if base != self.name && !base.is_empty() {
            names.push(base.trim_end_matches('p').to_string());
        }

        names.sort();
        names.dedup();
        names
    }
}

/// The first cleartext device unlocked from `device`.
pub fn cleartext_of(device: &str) -> Option<String> {
    holders_of(device).into_iter().next()
}

pub fn holders_of(device: &str) -> Vec<String> {
    Block::of(device)
        .map(|block| block.holders())
        .unwrap_or_default()
}

pub fn is_encrypted(device: &str) -> bool {
    Block::of(device).is_some_and(|block| block.is_encrypted())
}

/// The disk to power off for `device`.
pub fn disk_of(device: &str) -> Option<String> {
    Block::of(device)?.disk().map(|disk| disk.dev_path())
}

/// Every device to release before powering off `device`'s disk: the device,
/// its disk and the disk's partitions, and whatever each of them holds.
pub fn family_of(device: &str) -> Vec<String> {
    let mut family = HashSet::from([mountinfo::without_subvolume(device)]);

    if let Some(disk) = disk_of(device) {
        if let Some(block) = Block::of(&disk) {
            family.extend(block.partitions());
        }
        family.insert(disk);
    }

    for member in family.clone() {
        family.extend(holders_of(&member));
    }

    let mut family = family.into_iter().collect::<Vec<_>>();
    family.sort();
    family
}

/// Whether a mount source is a USB or removable device, or a partition of
/// one.
pub fn is_removable_source(source: &str) -> bool {
    if !source.starts_with("/dev/") {
        return false;
    }

    let source = mountinfo::without_subvolume(source);
    let real = std::fs::canonicalize(&source).unwrap_or_else(|_| PathBuf::from(source));
    let Some(name) = real.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let block = Block::named(name);

    block.is_usb()
        || block
            .with_disk_name()
            .into_iter()
            .any(|name| Block::named(name).is_removable())
}

/// What udev recorded about a device: its `E:` properties.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Udev(HashMap<String, String>);

impl Udev {
    fn read(block: &Block) -> Self {
        let Ok(dev_id) = std::fs::read_to_string(block.sys_path().join("dev")) else {
            return Self::default();
        };
        let data = Path::new(UDEV_DATA).join(format!("b{}", dev_id.trim()));

        std::fs::read_to_string(data)
            .map(|text| Self::parse(&text))
            .unwrap_or_default()
    }

    /// Reads a udev database record.
    pub fn parse(text: &str) -> Self {
        text.lines()
            .filter_map(|line| line.strip_prefix("E:"))
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.to_string(), decode(value)))
            .collect()
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    /// The filesystem type, when there is one.
    pub fn fs_type(&self) -> Option<&str> {
        self.get("ID_FS_TYPE").filter(|value| !value.is_empty())
    }

    /// LUKS and other crypto containers.
    pub fn is_encrypted(&self) -> bool {
        self.get("ID_FS_USAGE")
            .is_some_and(|usage| usage.eq_ignore_ascii_case("crypto"))
            || self.get("ID_FS_TYPE").is_some_and(|fs_type| {
                let fs_type = fs_type.to_lowercase();
                fs_type.contains("crypto") || fs_type.contains("luks")
            })
    }

    fn is_usb(&self) -> bool {
        self.get("ID_BUS")
            .or_else(|| self.get("ID_USB_TYPE"))
            .is_some_and(|bus| bus == "usb" || bus == "disk")
    }
}

impl FromIterator<(String, String)> for Udev {
    fn from_iter<I: IntoIterator<Item = (String, String)>>(pairs: I) -> Self {
        Self(pairs.into_iter().collect())
    }
}

/// Decodes udev's `\xHH` escapes. An incomplete or non-hex escape stays as
/// written; decoded bytes that aren't UTF-8 become U+FFFD.
pub fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut rest = bytes;

    while let Some((&first, tail)) = rest.split_first() {
        match tail {
            [b'x', high, low, after @ ..] if first == b'\\' => {
                if let (Some(high), Some(low)) = (hex_digit(*high), hex_digit(*low)) {
                    decoded.push(high * 16 + low);
                    rest = after;
                    continue;
                }
            }
            _ => {}
        }

        decoded.push(first);
        rest = tail;
    }

    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|digit| digit as u8)
}

#[cfg(test)]
mod tests;
