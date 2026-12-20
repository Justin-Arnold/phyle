//! Drives for the sidebar: the removable and user-visible filesystems that
//! are mounted, the USB devices that could be, and mounting, unlocking and
//! ejecting them. Also what kind of storage a path is on, in [`storage`].

mod block;
pub(crate) mod mountinfo;
mod naming;
pub mod storage;
mod udisks;

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::Serialize;

use crate::error::{Error, Result};
use crate::jobs;
use crate::model::Drive;
use crate::remote::Remotes;

use block::Block;
use mountinfo::{Mount, MountTable};
use naming::State;

/// What ejecting a drive did.
#[derive(Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Ejected {
    pub ejected: bool,
    /// The folders the drive was mounted at.
    pub mount_paths: Vec<String>,
}

/// Mounted and attachable drives, then every remote, sorted for the sidebar.
pub async fn list(remotes: &Remotes) -> Result<Vec<Drive>> {
    let mut drives = jobs::blocking_as("Volume scan failed", None, scan).await?;

    drives.extend(remotes.drive_entries()?);
    sort(&mut drives);
    Ok(drives)
}

pub async fn mount(device: String) -> Result<Drive> {
    let at = device.clone();
    jobs::blocking_as("Volume mount failed", Some(at), move || {
        udisks::mount(&device)
    })
    .await
}

pub async fn unlock(device: String, password: String) -> Result<Drive> {
    let at = device.clone();
    jobs::blocking_as("Volume unlock failed", Some(at), move || {
        udisks::unlock(&device, &password)
    })
    .await
}

/// Unmounts, locks and powers off a drive.
pub async fn eject(device: String) -> Result<Ejected> {
    let at = device.clone();
    jobs::blocking_as("Volume eject failed", Some(at), move || {
        udisks::eject(&device).map(|mount_paths| Ejected {
            ejected: true,
            mount_paths,
        })
    })
    .await
}

/// The drives on this machine: mounted filesystems first, then attached USB
/// devices not already listed. An encrypted device replaces the entry for
/// its mounted cleartext device.
fn scan() -> Result<Vec<Drive>> {
    let Some(table) = MountTable::read()? else {
        return Ok(Vec::new());
    };
    let mut paths = HashSet::new();
    let mut devices = HashSet::new();
    let mut drives = Vec::new();

    for drive in table.iter().filter_map(mounted) {
        devices.extend(drive.device_path.clone());

        if paths.insert(drive.path.clone()) {
            drives.push(drive);
        }
    }

    for drive in attached(&table.points_by_device())? {
        let Some(device) = drive.device_path.clone() else {
            continue;
        };

        if !devices.insert(device) {
            continue;
        }

        if drive.path.is_empty() || paths.insert(drive.path.clone()) {
            drives.push(drive);
        } else if drive.is_encrypted {
            if let Some(listed) = drives.iter_mut().find(|listed| listed.path == drive.path) {
                *listed = drive;
            }
        }
    }

    sort(&mut drives);
    Ok(drives)
}

/// The drive mounted from `device`, if it is mounted.
fn mounted_drive(device: &str) -> Result<Option<Drive>> {
    Ok(scan()?.into_iter().find(|drive| {
        drive
            .device_path
            .as_deref()
            .is_some_and(|mounted| mountinfo::same_device(mounted, device))
            && drive.is_mounted
            && !drive.path.is_empty()
    }))
}

/// A mount as a drive, when it is a real filesystem on a folder a user
/// would look in or on a removable device.
fn mounted(mount: &Mount) -> Option<Drive> {
    if mount.is_pseudo() {
        return None;
    }

    let source = mountinfo::without_subvolume(mount.source.as_deref().unwrap_or(""));
    let point = Path::new(&mount.point);

    if (!mountinfo::is_user_visible(point) && !block::is_removable_source(&source))
        || !point.is_dir()
    {
        return None;
    }

    Some(Drive {
        name: naming::mounted_name(point, &source),
        path: mount.point.clone(),
        detail: naming::free_space(point),
        device_path: source.starts_with("/dev/").then_some(source),
        is_removable: true,
        is_mounted: true,
        is_encrypted: false,
        needs_unlock: false,
        capabilities: None,
        health: None,
    })
}

/// The USB block devices that hold a filesystem or are mounted, from sysfs.
/// `points` maps devices to where they are mounted.
fn attached(points: &HashMap<String, String>) -> Result<Vec<Drive>> {
    let sys_block = Path::new("/sys/class/block");
    let entries = match std::fs::read_dir(sys_block) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(Error::io("Read block devices", sys_block, error)),
    };
    let mut drives = Vec::new();

    for entry in entries {
        let entry = entry.map_err(|error| Error::io("Read block device", sys_block, error))?;
        let block = Block::named(entry.file_name().to_string_lossy());

        if block.is_virtual() || !block.is_usb() {
            continue;
        }

        let device = block.dev_path();
        let udev = block.udev();
        let is_encrypted = udev.is_encrypted();
        let cleartext = is_encrypted.then(|| block::cleartext_of(&device)).flatten();
        let mounted_device = cleartext.as_deref().unwrap_or(&device);
        let has_filesystem = udev.fs_type().is_some();

        if !has_filesystem && (block.has_children() || !points.contains_key(mounted_device)) {
            continue;
        }

        let mount_path = points
            .get(mounted_device)
            .filter(|path| Path::new(path.as_str()).is_dir())
            .cloned();
        let needs_unlock = is_encrypted && cleartext.is_none();
        let state = match &mount_path {
            _ if needs_unlock => State::Locked,
            None if is_encrypted => State::Unlocked,
            Some(path) => State::Mounted(Path::new(path)),
            None => State::Unmounted,
        };

        drives.push(Drive {
            name: naming::attached_name(&block.name, &udev),
            detail: state.detail(block.size()),
            is_mounted: mount_path.is_some(),
            path: mount_path.unwrap_or_default(),
            device_path: Some(device),
            is_removable: true,
            is_encrypted,
            needs_unlock,
            capabilities: None,
            health: None,
        });
    }

    Ok(drives)
}

/// Sidebar order: by name ignoring case, then by path.
fn sort(drives: &mut [Drive]) {
    drives.sort_by(|left, right| {
        left.name
            .to_lowercase()
            .cmp(&right.name.to_lowercase())
            .then_with(|| left.path.cmp(&right.path))
    });
}

#[cfg(test)]
mod tests;
