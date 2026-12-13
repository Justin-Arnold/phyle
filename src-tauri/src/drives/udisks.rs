//! Mounting, unlocking and ejecting drives through `udisksctl`, which asks
//! polkit for permission the way the desktop's own file manager does.

use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use crate::error::{Error, ErrorKind, Result};
use crate::model::Drive;
use crate::paths;

use super::mountinfo::{self, MountTable};
use super::{block, mounted_drive};

/// How often, and how many times, to look for a device udisks has just set
/// up.
const SETTLE_POLL: Duration = Duration::from_millis(150);
const SETTLE_TRIES: usize = 20;

/// Mounts `device`, or its cleartext device when it is an unlocked
/// encrypted volume. A device that is already mounted is returned as it is.
pub fn mount(device: &str) -> Result<Drive> {
    let device = checked(device)?;

    if block::is_encrypted(device) {
        if let Some(cleartext) = block::cleartext_of(device) {
            return mount(&cleartext);
        }
    }

    if let Some(drive) = mounted_drive(device)? {
        return Ok(drive);
    }

    Call::new("mount the volume", device).run(["mount", "-b", device])?;

    settle(|| mounted_drive(device))?.ok_or_else(|| {
        Error::new(
            ErrorKind::Drive,
            "The volume mounted, but Phyle could not find its mount path yet.",
        )
        .at(device)
    })
}

/// Unlocks the encrypted `device` with `password`, then mounts its
/// cleartext device.
pub fn unlock(device: &str, password: &str) -> Result<Drive> {
    let device = checked(device)?;

    if password.is_empty() {
        return Err(Error::new(
            ErrorKind::Drive,
            "A password is required to unlock this encrypted volume.",
        )
        .at(device));
    }

    if let Some(cleartext) = block::cleartext_of(device) {
        return mount(&cleartext);
    }

    let key = KeyFile::write(password, device)?;
    let output = Call::new("unlock the volume", device).run_or(
        [
            OsStr::new("unlock"),
            "-b".as_ref(),
            device.as_ref(),
            "--key-file".as_ref(),
            key.0.as_os_str(),
        ],
        |detail| unlock_failed(device, detail),
    );
    drop(key);

    if let Some(cleartext) = cleartext_in(&output?) {
        return mount(&cleartext);
    }

    match settle(|| Ok(block::cleartext_of(device)))? {
        Some(cleartext) => mount(&cleartext),
        None => Err(Error::new(
            ErrorKind::Drive,
            "The volume unlocked, but Phyle could not find its cleartext device yet.",
        )
        .at(device)),
    }
}

/// Unmounts everything on `device`'s disk, locks its encrypted volumes and
/// powers the disk off. Returns the folders it was mounted at, sorted.
pub fn eject(device: &str) -> Result<Vec<String>> {
    let device = checked(device)?;
    let family = block::family_of(device);
    let mounts = MountTable::read()?
        .map(|table| table.mounts_of(&family))
        .unwrap_or_default();

    let mut points = mounts
        .iter()
        .map(|(_, point)| point.clone())
        .collect::<Vec<_>>();
    points.sort();
    points.dedup();

    let mut unmounted = std::collections::HashSet::new();
    for (mounted, _) in &mounts {
        if unmounted.insert(mountinfo::canonical_device(mounted)) {
            Call::new("unmount the volume", mounted).run(["unmount", "-b", mounted])?;
        }
    }

    for encrypted in family.iter().filter(|member| block::is_encrypted(member)) {
        for cleartext in block::holders_of(encrypted) {
            Call::new("lock the encrypted volume", encrypted).run(["lock", "-b", &cleartext])?;
        }
    }

    let disk = block::disk_of(device).unwrap_or_else(|| device.to_string());
    match Call::new("power off the device", &disk).run(["power-off", "-b", &disk]) {
        Ok(_) => Ok(points),
        Err(error) if disk != device => Call::new("power off the device", device)
            .run(["power-off", "-b", device])
            .map(|_| points)
            .map_err(|_| error),
        Err(error) => Err(error),
    }
}

/// `device` trimmed, when it is a `/dev/` path.
fn checked(device: &str) -> Result<&str> {
    let device = device.trim();

    if !device.starts_with("/dev/") {
        return Err(Error::new(
            ErrorKind::InvalidPath,
            "Volume device path must start with /dev/.",
        )
        .at(device));
    }

    Ok(device)
}

/// Asks `probe` until it finds something, waiting between tries.
fn settle<T>(mut probe: impl FnMut() -> Result<Option<T>>) -> Result<Option<T>> {
    for _ in 0..SETTLE_TRIES {
        if let Some(found) = probe()? {
            return Ok(Some(found));
        }

        thread::sleep(SETTLE_POLL);
    }

    Ok(None)
}

/// One udisksctl run for `device`. `action` completes "Unable to …" in its
/// errors, such as "mount the volume".
struct Call<'a> {
    action: &'a str,
    device: &'a str,
}

impl<'a> Call<'a> {
    fn new(action: &'a str, device: &'a str) -> Self {
        Self { action, device }
    }

    /// Runs udisksctl with `args` and returns what it printed.
    fn run<I, S>(&self, args: I) -> Result<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.run_or(args, |detail| {
            let message = if detail.is_empty() {
                format!("Unable to {}.", self.action)
            } else {
                format!("Unable to {}: {detail}", self.action)
            };
            Error::new(ErrorKind::Drive, message).at(self.device)
        })
    }

    /// Like [`Call::run`], with `failed` making the error from what a
    /// failing run printed: its stderr, else its stdout, trimmed.
    fn run_or<I, S>(&self, args: I, failed: impl FnOnce(&str) -> Error) -> Result<String>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let output = Command::new("udisksctl")
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|error| {
                Error::new(
                    ErrorKind::Drive,
                    format!("Unable to start udisksctl to {}: {error}", self.action),
                )
                .at(self.device)
            })?;
        let stdout = String::from_utf8_lossy(&output.stdout).into_owned();

        if output.status.success() {
            return Ok(stdout);
        }

        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = match stderr.trim() {
            "" => stdout.trim(),
            stderr => stderr,
        };

        Err(failed(detail))
    }
}

/// An unlock failure: a rejected password when udisks says so, else the
/// detail it gave.
fn unlock_failed(device: &str, detail: &str) -> Error {
    const REJECTIONS: [&str; 5] = [
        "incorrect passphrase",
        "no key available",
        "not a valid passphrase",
        "failed to activate device",
        "authentication failed",
    ];
    let lower = detail.to_lowercase();

    let error = if REJECTIONS.iter().any(|phrase| lower.contains(phrase)) {
        Error::new(
            ErrorKind::UnlockRejected,
            "The encrypted volume password was not accepted.",
        )
    } else if detail.is_empty() {
        Error::new(ErrorKind::Drive, "Unable to unlock the encrypted volume.")
    } else {
        Error::new(
            ErrorKind::Drive,
            format!("Unable to unlock the encrypted volume: {detail}"),
        )
    };

    error.at(device)
}

/// The cleartext device in udisksctl's "Unlocked /dev/sdb1 as /dev/dm-3."
fn cleartext_in(output: &str) -> Option<String> {
    let (_, rest) = output.split_once(" as ")?;
    let device = rest
        .trim()
        .trim_end_matches('.')
        .split_whitespace()
        .next()?
        .trim_end_matches('.');

    device.starts_with("/dev/").then(|| device.to_string())
}

/// A password in a fresh owner-only temp file, for `udisksctl --key-file`.
/// Removed when dropped.
struct KeyFile(PathBuf);

impl KeyFile {
    fn write(password: &str, device: &str) -> Result<Self> {
        let failed = |detail: String| {
            Error::new(
                ErrorKind::Drive,
                format!("Unable to prepare the encrypted volume password{detail}"),
            )
            .at(device)
        };

        for _ in 0..16 {
            let name = format!(
                "phyle-udisks-key-{}-{}",
                std::process::id(),
                paths::nonce(18)
            );
            let path = std::env::temp_dir().join(name);
            let mut file = match OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&path)
            {
                Ok(file) => file,
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(failed(format!(": {error}"))),
            };
            let key = Self(path);

            return match file
                .write_all(password.as_bytes())
                .and_then(|_| file.sync_all())
            {
                Ok(()) => Ok(key),
                Err(error) => Err(failed(format!(": {error}"))),
            };
        }

        Err(failed(".".to_string()))
    }
}

impl Drop for KeyFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

#[cfg(test)]
mod tests;
