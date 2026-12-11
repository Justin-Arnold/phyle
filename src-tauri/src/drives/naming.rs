//! What the sidebar shows for a drive: its name, and a detail line with its
//! size, free space or lock state.

use std::path::Path;

use super::block::Udev;

/// An attached drive's state, as its detail line words it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State<'a> {
    /// Encrypted and not unlocked yet.
    Locked,
    /// Unlocked, with its cleartext device not mounted.
    Unlocked,
    Mounted(&'a Path),
    Unmounted,
}

impl State<'_> {
    /// The detail line for a drive of `size` bytes in this state.
    pub fn detail(self, size: Option<u64>) -> Option<String> {
        let label = match self {
            Self::Locked => "Encrypted • Locked",
            Self::Unlocked => "Encrypted • Unlocked",
            Self::Unmounted => "Not mounted",
            Self::Mounted(path) => {
                return free_space(path)
                    .or_else(|| size.map(|bytes| format!("{} mounted", size_text(bytes))));
            }
        };

        Some(match size {
            Some(bytes) => format!("{} • {label}", size_text(bytes)),
            None => label.to_string(),
        })
    }
}

/// A mounted drive's name: its mount folder's, else its source.
pub fn mounted_name(point: &Path, source: &str) -> String {
    point
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map_or_else(|| source.to_string(), str::to_owned)
}

/// An attached drive's name: its filesystem label, else its partition name,
/// else its model, else the kernel name, each skipped when blank.
/// Underscores read as spaces.
pub fn attached_name(kernel_name: &str, udev: &Udev) -> String {
    ["ID_FS_LABEL", "ID_PART_ENTRY_NAME", "ID_MODEL"]
        .into_iter()
        .filter_map(|key| udev.get(key))
        .map(readable)
        .find(|name| !name.is_empty())
        .unwrap_or_else(|| kernel_name.to_string())
}

/// A udev name made readable: underscores as spaces, then trimmed.
pub fn readable(name: &str) -> String {
    name.replace('_', " ").trim().to_string()
}

/// "… available" for the filesystem at `path`, from statvfs.
pub fn free_space(path: &Path) -> Option<String> {
    use std::os::unix::ffi::OsStrExt;

    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::zeroed();

    // SAFETY: `path` is a valid C string, and `stats` is writable memory the
    // size of a `statvfs`.
    if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return None;
    }

    // SAFETY: statvfs succeeded, so it filled `stats`.
    let stats = unsafe { stats.assume_init() };
    let block_size = if stats.f_frsize > 0 {
        stats.f_frsize
    } else {
        stats.f_bsize
    };

    Some(format!(
        "{} available",
        size_text(stats.f_bavail.saturating_mul(block_size))
    ))
}

/// A byte count in binary units: whole bytes below 1 KB, then one decimal
/// below 100 and none above, up to TB.
pub fn size_text(bytes: u64) -> String {
    const SCALE: [&str; 5] = ["bytes", "KB", "MB", "GB", "TB"];

    if bytes < 1024 {
        return format!("{bytes} bytes");
    }

    let mut value = bytes as f64;
    let mut unit = 0;

    while value >= 1024.0 && unit < SCALE.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }

    let decimals = if value >= 100.0 { 0 } else { 1 };
    format!("{value:.decimals$} {}", SCALE[unit])
}

#[cfg(test)]
mod tests;
