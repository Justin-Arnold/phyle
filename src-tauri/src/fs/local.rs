use std::ffi::CStr;
use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::fs::models::{
    FileEntry, FileEntryKind, FileMetadata, FilePermissions, FsError, FsResult, PermissionSet,
};
use crate::fs::provider::FileProvider;

#[derive(Debug, Default)]
pub struct LocalFileProvider;

impl LocalFileProvider {
    pub fn new() -> Self {
        Self
    }

    pub fn home_dir() -> FsResult<PathBuf> {
        if let Some(home) = std::env::var_os("HOME") {
            return Ok(PathBuf::from(home));
        }

        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return Ok(PathBuf::from(profile));
        }

        std::env::current_dir().map_err(|error| {
            FsError::new(
                "home_not_found",
                format!("Unable to resolve a home directory: {error}"),
                None,
            )
        })
    }

    fn expand_path(&self, path: &str) -> FsResult<PathBuf> {
        let trimmed = path.trim();

        if trimmed.is_empty() {
            return Self::home_dir();
        }

        if trimmed == "~" {
            return Self::home_dir();
        }

        if let Some(rest) = trimmed.strip_prefix("~/") {
            return Ok(Self::home_dir()?.join(rest));
        }

        Ok(PathBuf::from(trimmed))
    }

    fn entry_from_path(path: &Path) -> FsResult<FileEntry> {
        let symlink_metadata = fs::symlink_metadata(path)
            .map_err(|error| FsError::io("Unable to read file metadata", path, error))?;
        let is_symlink = symlink_metadata.file_type().is_symlink();
        let metadata = if is_symlink {
            fs::metadata(path).unwrap_or(symlink_metadata)
        } else {
            symlink_metadata
        };

        let kind = if metadata.is_dir() {
            FileEntryKind::Directory
        } else if metadata.is_file() {
            FileEntryKind::File
        } else if is_symlink {
            FileEntryKind::Symlink
        } else {
            FileEntryKind::Other
        };

        let name = path
            .file_name()
            .unwrap_or_else(|| OsStr::new(""))
            .to_string_lossy()
            .into_owned();
        let is_hidden = name.starts_with('.');
        let size = if metadata.is_file() {
            Some(metadata.len())
        } else {
            None
        };

        Ok(FileEntry {
            name,
            path: path.to_string_lossy().into_owned(),
            kind,
            size,
            modified_at: modified_seconds(&metadata),
            is_hidden,
            is_symlink,
            is_readonly: metadata.permissions().readonly(),
            tag_color: None,
            error: None,
        })
    }

    /// An entry whose metadata couldn't be read. Its kind comes from the
    /// directory entry itself, which needs no stat of the item.
    fn unreadable_entry(entry: &fs::DirEntry, error: FsError) -> FileEntry {
        let path = entry.path();
        let file_type = entry.file_type().ok();
        let kind = match file_type {
            Some(kind) if kind.is_dir() => FileEntryKind::Directory,
            Some(kind) if kind.is_file() => FileEntryKind::File,
            Some(kind) if kind.is_symlink() => FileEntryKind::Symlink,
            _ => FileEntryKind::Other,
        };
        let name = entry.file_name().to_string_lossy().into_owned();

        FileEntry {
            is_hidden: name.starts_with('.'),
            name,
            path: path.to_string_lossy().into_owned(),
            kind,
            size: None,
            modified_at: None,
            is_symlink: file_type.is_some_and(|kind| kind.is_symlink()),
            is_readonly: true,
            tag_color: None,
            error: Some(error.message),
        }
    }

    fn destination_exists_error(path: &Path) -> FsError {
        FsError::new(
            "destination_exists",
            "An item already exists at the destination.",
            Some(path.to_string_lossy().into_owned()),
        )
    }

    fn destination_type_error(path: &Path) -> FsError {
        FsError::new(
            "destination_type_conflict",
            "The existing destination has an incompatible type.",
            Some(path.to_string_lossy().into_owned()),
        )
    }

    fn path_exists(path: &Path) -> FsResult<bool> {
        match fs::symlink_metadata(path) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(FsError::io(
                "Unable to read destination metadata",
                path,
                error,
            )),
        }
    }

    fn copy_recursive(from: &Path, to: &Path, overwrite: bool) -> FsResult<()> {
        let symlink_metadata = fs::symlink_metadata(from)
            .map_err(|error| FsError::io("Unable to read source metadata", from, error))?;

        if !overwrite && Self::path_exists(to)? {
            return Err(Self::destination_exists_error(to));
        }

        if symlink_metadata.file_type().is_symlink() {
            return Self::copy_symlink(from, to, overwrite);
        }

        let metadata = symlink_metadata;

        if metadata.is_dir() {
            if overwrite && Self::path_exists(to)? {
                return Err(Self::destination_type_error(to));
            }

            fs::create_dir_all(to).map_err(|error| {
                FsError::io("Unable to create destination directory", to, error)
            })?;

            for child in fs::read_dir(from)
                .map_err(|error| FsError::io("Unable to read source directory", from, error))?
            {
                let child = child.map_err(|error| {
                    FsError::io("Unable to read source directory entry", from, error)
                })?;
                Self::copy_recursive(&child.path(), &to.join(child.file_name()), overwrite)?;
            }

            return Ok(());
        }

        if overwrite && Self::path_exists(to)? {
            let target_metadata = fs::symlink_metadata(to)
                .map_err(|error| FsError::io("Unable to read destination metadata", to, error))?;

            if target_metadata.is_dir() {
                return Err(Self::destination_type_error(to));
            }

            fs::remove_file(to)
                .map_err(|error| FsError::io("Unable to replace existing file", to, error))?;
        }

        fs::copy(from, to)
            .map(|_| ())
            .map_err(|error| FsError::io("Unable to copy file", from, error))
    }

    fn copy_symlink(from: &Path, to: &Path, overwrite: bool) -> FsResult<()> {
        if overwrite && Self::path_exists(to)? {
            let target_metadata = fs::symlink_metadata(to)
                .map_err(|error| FsError::io("Unable to read destination metadata", to, error))?;

            if target_metadata.is_dir() && !target_metadata.file_type().is_symlink() {
                return Err(Self::destination_type_error(to));
            }

            fs::remove_file(to).map_err(|error| {
                FsError::io("Unable to replace existing symbolic link", to, error)
            })?;
        }

        let target = fs::read_link(from)
            .map_err(|error| FsError::io("Unable to read symbolic link", from, error))?;

        create_symlink(&target, to, from)
    }

    fn delete_path(path: &Path) -> FsResult<()> {
        let metadata = fs::symlink_metadata(path)
            .map_err(|error| FsError::io("Unable to read item before delete", path, error))?;

        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            fs::remove_dir_all(path)
                .map_err(|error| FsError::io("Unable to delete directory", path, error))
        } else {
            fs::remove_file(path).map_err(|error| FsError::io("Unable to delete file", path, error))
        }
    }

    fn cleanup_partial_copy(path: &Path) {
        let Ok(metadata) = fs::symlink_metadata(path) else {
            return;
        };

        let _ = if metadata.is_dir() && !metadata.file_type().is_symlink() {
            fs::remove_dir_all(path)
        } else {
            fs::remove_file(path)
        };
    }

    fn temporary_move_path(to: &Path) -> FsResult<PathBuf> {
        let parent = to.parent().unwrap_or_else(|| Path::new("."));

        for attempt in 0..100 {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let candidate = parent.join(format!(
                ".phyle-move-{}-{nonce}-{attempt}.tmp",
                std::process::id()
            ));

            if !candidate.exists() {
                return Ok(candidate);
            }
        }

        Err(FsError::new(
            "temporary_path_unavailable",
            "Unable to reserve a temporary destination for the move.",
            Some(to.to_string_lossy().into_owned()),
        ))
    }
}

impl FileProvider for LocalFileProvider {
    fn list(&self, path: &str) -> FsResult<Vec<FileEntry>> {
        let directory = self.expand_path(path)?;
        let metadata = fs::metadata(&directory)
            .map_err(|error| FsError::io("Unable to read directory metadata", &directory, error))?;

        if !metadata.is_dir() {
            return Err(FsError::new(
                "not_directory",
                "Path is not a directory.",
                Some(directory.to_string_lossy().into_owned()),
            ));
        }

        let mut entries = Vec::new();
        let read_dir = fs::read_dir(&directory)
            .map_err(|error| FsError::io("Unable to list directory", &directory, error))?;

        // One entry that can't be read (a dead FUSE mount, a permission
        // error) must not blank the whole folder: list it with its error.
        for entry in read_dir.flatten() {
            let path = entry.path();
            entries.push(
                Self::entry_from_path(&path)
                    .unwrap_or_else(|error| Self::unreadable_entry(&entry, error)),
            );
        }

        sort_entries(&mut entries);
        Ok(entries)
    }

    fn stat(&self, path: &str) -> FsResult<FileMetadata> {
        let path = self.expand_path(path)?;
        let entry = Self::entry_from_path(&path)?;
        let symlink_metadata = fs::symlink_metadata(&path)
            .map_err(|error| FsError::io("Unable to read file metadata", &path, error))?;
        let metadata = if entry.is_symlink {
            fs::metadata(&path).unwrap_or(symlink_metadata)
        } else {
            symlink_metadata
        };

        Ok(FileMetadata {
            path: entry.path,
            kind: entry.kind,
            size: entry.size,
            modified_at: entry.modified_at,
            created_at: time_seconds(metadata.created().ok()),
            accessed_at: time_seconds(metadata.accessed().ok()),
            is_hidden: entry.is_hidden,
            is_symlink: entry.is_symlink,
            is_readonly: entry.is_readonly,
            permissions: permissions_for_metadata(&metadata),
        })
    }

    fn create_dir(&self, path: &str) -> FsResult<()> {
        let path = self.expand_path(path)?;
        fs::create_dir(&path)
            .map_err(|error| FsError::io("Unable to create directory", &path, error))
    }

    fn create_file(&self, path: &str) -> FsResult<()> {
        let path = self.expand_path(path)?;
        // create_new fails if the path already exists, so we never clobber a file.
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map(|_| ())
            .map_err(|error| FsError::io("Unable to create file", &path, error))
    }

    fn set_permissions(&self, path: &str, mode: u32, recursive: bool) -> FsResult<()> {
        let path = self.expand_path(path)?;
        apply_mode(&path, mode & 0o7777, recursive)
    }

    fn rename(&self, from: &str, to: &str) -> FsResult<()> {
        let from = self.expand_path(from)?;
        let to = self.expand_path(to)?;
        fs::rename(&from, &to).map_err(|error| FsError::io("Unable to rename item", &from, error))
    }

    fn delete(&self, path: &str) -> FsResult<()> {
        let path = self.expand_path(path)?;
        Self::delete_path(&path)
    }

    fn copy(&self, from: &str, to: &str, overwrite: bool) -> FsResult<()> {
        let from = self.expand_path(from)?;
        let to = self.expand_path(to)?;
        let existed_before = Self::path_exists(&to)?;

        if !overwrite && existed_before {
            return Err(Self::destination_exists_error(&to));
        }

        match Self::copy_recursive(&from, &to, overwrite) {
            Ok(()) => Ok(()),
            Err(error) => {
                if !overwrite && !existed_before {
                    Self::cleanup_partial_copy(&to);
                }

                Err(error)
            }
        }
    }

    fn move_item(&self, from: &str, to: &str, overwrite: bool) -> FsResult<()> {
        let from = self.expand_path(from)?;
        let to = self.expand_path(to)?;

        if !overwrite && Self::path_exists(&to)? {
            return Err(Self::destination_exists_error(&to));
        }

        if overwrite && Self::path_exists(&to)? {
            let from_metadata = fs::symlink_metadata(&from)
                .map_err(|error| FsError::io("Unable to read source metadata", &from, error))?;
            let target_metadata = fs::symlink_metadata(&to)
                .map_err(|error| FsError::io("Unable to read destination metadata", &to, error))?;

            if from_metadata.is_dir() || target_metadata.is_dir() {
                return Err(Self::destination_type_error(&to));
            }
        }

        match fs::rename(&from, &to) {
            Ok(()) => Ok(()),
            Err(error) if is_cross_device_error(&error) => {
                let temporary_to = Self::temporary_move_path(&to)?;

                if let Err(copy_error) = Self::copy_recursive(&from, &temporary_to, false) {
                    Self::cleanup_partial_copy(&temporary_to);
                    return Err(copy_error);
                }

                if let Err(replace_error) = fs::rename(&temporary_to, &to) {
                    Self::cleanup_partial_copy(&temporary_to);
                    return Err(FsError::io(
                        "Unable to place moved item",
                        &to,
                        replace_error,
                    ));
                }

                Self::delete_path(&from)
            }
            Err(error) => Err(FsError::io("Unable to move item", &from, error)),
        }
    }
}

fn is_cross_device_error(error: &std::io::Error) -> bool {
    error.raw_os_error() == Some(18)
}

fn create_symlink(target: &Path, link: &Path, _source_link: &Path) -> FsResult<()> {
    std::os::unix::fs::symlink(target, link)
        .map_err(|error| FsError::io("Unable to create symbolic link", link, error))
}

// Add the search/execute bit wherever the matching read bit is set. Applied to
// sub-directories during a recursive chmod so the tree stays navigable even when
// the chosen mode (e.g. 0o644) has no execute bit — the classic `chmod -R` trap.
fn with_search_bits(mode: u32) -> u32 {
    let mut result = mode;
    if mode & 0o400 != 0 {
        result |= 0o100;
    }
    if mode & 0o040 != 0 {
        result |= 0o010;
    }
    if mode & 0o004 != 0 {
        result |= 0o001;
    }
    result
}

fn chmod_one(path: &Path, mode: u32) -> FsResult<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))
        .map_err(|error| FsError::io("Unable to set permissions", path, error))
}

fn apply_mode(path: &Path, mode: u32, recursive: bool) -> FsResult<()> {
    if recursive {
        let metadata = fs::symlink_metadata(path)
            .map_err(|error| FsError::io("Unable to read item metadata", path, error))?;

        if metadata.is_dir() {
            apply_mode_to_children(path, mode)?;
        }
    }

    // The item itself is chmod'd last (bottom-up) so that choosing a mode without
    // the search bit on a directory doesn't block descending into it first.
    chmod_one(path, mode)
}

fn apply_mode_to_children(dir: &Path, mode: u32) -> FsResult<()> {
    let dir_mode = with_search_bits(mode);

    for child in fs::read_dir(dir)
        .map_err(|error| FsError::io("Unable to read source directory", dir, error))?
    {
        let child =
            child.map_err(|error| FsError::io("Unable to read directory entry", dir, error))?;
        let child_path = child.path();
        let metadata = fs::symlink_metadata(&child_path)
            .map_err(|error| FsError::io("Unable to read item metadata", &child_path, error))?;

        // Symlinks are skipped: chmod would follow to the target, which is rarely
        // intended during a recursive permission change.
        if metadata.file_type().is_symlink() {
            continue;
        }

        if metadata.is_dir() {
            apply_mode_to_children(&child_path, mode)?;
            chmod_one(&child_path, dir_mode)?;
        } else {
            chmod_one(&child_path, mode)?;
        }
    }

    Ok(())
}

fn modified_seconds(metadata: &fs::Metadata) -> Option<u64> {
    time_seconds(metadata.modified().ok())
}

fn time_seconds(time: Option<SystemTime>) -> Option<u64> {
    time.and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs())
}

pub(crate) fn permissions_for_metadata(metadata: &fs::Metadata) -> Option<FilePermissions> {
    let mode = metadata.mode() & 0o7777;
    Some(file_permissions_from_unix_mode(
        mode,
        Some(metadata.uid()),
        Some(metadata.gid()),
        true,
    ))
}

pub(crate) fn file_permissions_from_unix_mode(
    mode: u32,
    uid: Option<u32>,
    gid: Option<u32>,
    resolve_names: bool,
) -> FilePermissions {
    FilePermissions {
        owner: permission_set(mode, 0o400, 0o200, 0o100),
        group: permission_set(mode, 0o040, 0o020, 0o010),
        others: permission_set(mode, 0o004, 0o002, 0o001),
        symbolic: symbolic_mode(mode),
        octal: format!("{:03o}", mode & 0o777),
        mode,
        owner_name: uid.and_then(|uid| resolve_names.then(|| user_name_for_id(uid)).flatten()),
        group_name: gid.and_then(|gid| resolve_names.then(|| group_name_for_id(gid)).flatten()),
        uid,
        gid,
    }
}

fn permission_set(mode: u32, read: u32, write: u32, execute: u32) -> PermissionSet {
    PermissionSet {
        read: mode & read != 0,
        write: mode & write != 0,
        execute: mode & execute != 0,
    }
}

fn symbolic_mode(mode: u32) -> String {
    let bits = [
        (0o400, 'r'),
        (0o200, 'w'),
        (0o100, 'x'),
        (0o040, 'r'),
        (0o020, 'w'),
        (0o010, 'x'),
        (0o004, 'r'),
        (0o002, 'w'),
        (0o001, 'x'),
    ];

    bits.into_iter()
        .map(|(bit, character)| if mode & bit != 0 { character } else { '-' })
        .collect()
}

fn user_name_for_id(uid: u32) -> Option<String> {
    user_name(uid)
}

fn group_name_for_id(gid: u32) -> Option<String> {
    group_name(gid)
}

fn user_name(uid: u32) -> Option<String> {
    let mut passwd = std::mem::MaybeUninit::<libc::passwd>::uninit();
    let mut result = std::ptr::null_mut();
    let mut buffer = vec![0; 4096];

    let status = unsafe {
        libc::getpwuid_r(
            uid,
            passwd.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut result,
        )
    };

    if status != 0 || result.is_null() {
        return None;
    }

    let passwd = unsafe { passwd.assume_init() };
    c_string(passwd.pw_name)
}

fn group_name(gid: u32) -> Option<String> {
    let mut group = std::mem::MaybeUninit::<libc::group>::uninit();
    let mut result = std::ptr::null_mut();
    let mut buffer = vec![0; 4096];

    let status = unsafe {
        libc::getgrgid_r(
            gid,
            group.as_mut_ptr(),
            buffer.as_mut_ptr(),
            buffer.len(),
            &mut result,
        )
    };

    if status != 0 || result.is_null() {
        return None;
    }

    let group = unsafe { group.assume_init() };
    c_string(group.gr_name)
}

fn c_string(value: *const libc::c_char) -> Option<String> {
    if value.is_null() {
        return None;
    }

    Some(
        unsafe { CStr::from_ptr(value) }
            .to_string_lossy()
            .into_owned(),
    )
}

fn sort_entries(entries: &mut [FileEntry]) {
    entries.sort_by_cached_key(|entry| {
        (
            entry.kind.sort_rank(),
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_root(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "phyle-local-fs-{name}-{}-{nonce}",
            std::process::id()
        ));

        fs::create_dir_all(&root).expect("create test root");
        root
    }

    fn cleanup(path: &Path) {
        let _ = fs::remove_dir_all(path);
    }

    #[test]
    fn a_folder_lists_even_when_its_entries_cannot_be_read() {
        use std::os::unix::fs::PermissionsExt;

        let root = test_root("unreadable-entries");
        let folder = root.join("no-search");
        fs::create_dir_all(folder.join("child-dir")).expect("create child dir");
        fs::write(folder.join("child.txt"), "x").expect("write child file");
        // Readable but not searchable: the names list, but no entry can be stat'ed,
        // the same way a dead mount inside a folder fails.
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o444)).expect("chmod folder");

        let result = LocalFileProvider::new().list(&folder.to_string_lossy());
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).expect("restore folder");
        cleanup(&root);

        let entries = result.expect("the folder still lists");
        assert_eq!(entries.len(), 2);

        // root can stat anything, so the errors only show for a normal user.
        if unsafe { libc::geteuid() } != 0 {
            assert!(entries.iter().all(|entry| entry.error.is_some()));
            let directory = entries
                .iter()
                .find(|entry| entry.name == "child-dir")
                .expect("child dir listed");
            assert_eq!(directory.kind, FileEntryKind::Directory);
        }
    }

    #[test]
    fn create_file_makes_empty_file_and_refuses_to_clobber() {
        let root = test_root("create-file");
        let target = root.join("notes.txt");
        let provider = LocalFileProvider::new();

        provider
            .create_file(&target.to_string_lossy())
            .expect("create empty file");
        assert!(target.is_file());
        assert_eq!(fs::read_to_string(&target).expect("read created file"), "");

        // A second create must not truncate the now-populated file.
        fs::write(&target, "keep me").expect("write content");
        let error = provider
            .create_file(&target.to_string_lossy())
            .expect_err("create should refuse an existing path");
        assert_eq!(error.code, "io_error");
        assert_eq!(
            fs::read_to_string(&target).expect("read preserved file"),
            "keep me"
        );

        cleanup(&root);
    }

    #[test]
    fn set_permissions_applies_mode_and_keeps_subdirs_navigable() {
        use std::os::unix::fs::PermissionsExt;

        let root = test_root("set-perms");
        let provider = LocalFileProvider::new();

        // Non-recursive: the exact mode is applied to a single file.
        let file = root.join("f.txt");
        fs::write(&file, "x").expect("write file");
        provider
            .set_permissions(&file.to_string_lossy(), 0o640, false)
            .expect("chmod file");
        assert_eq!(
            fs::metadata(&file).expect("file meta").permissions().mode() & 0o777,
            0o640
        );

        // Recursive with a no-execute mode (0o644): files get it literally, but
        // sub-directories gain the search bit (0o755) so the tree stays navigable.
        // Bottom-up ordering means this must not deadlock on the lost search bit.
        let dir = root.join("d");
        let sub = dir.join("sub");
        fs::create_dir_all(&sub).expect("nested dirs");
        let inner = sub.join("g.txt");
        fs::write(&inner, "y").expect("write inner");

        provider
            .set_permissions(&dir.to_string_lossy(), 0o644, true)
            .expect("recursive chmod");

        assert_eq!(
            fs::metadata(&dir).expect("dir meta").permissions().mode() & 0o777,
            0o644,
            "top directory keeps the literal chosen mode"
        );

        // Restore the top dir's search bit so the test can inspect descendants
        // (setting a directory to a no-execute mode locks traversal into it).
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).expect("restore search");

        assert_eq!(
            fs::metadata(&sub).expect("sub meta").permissions().mode() & 0o777,
            0o755,
            "sub-directory gains the search bit"
        );
        assert_eq!(
            fs::metadata(&inner)
                .expect("inner meta")
                .permissions()
                .mode()
                & 0o777,
            0o644,
            "nested file gets the literal mode"
        );

        cleanup(&root);
    }

    #[test]
    fn copy_file_requires_explicit_overwrite_for_existing_destination() {
        let root = test_root("copy-file-conflict");
        let source = root.join("source.txt");
        let destination = root.join("destination.txt");
        fs::write(&source, "incoming").expect("write source");
        fs::write(&destination, "existing").expect("write destination");
        let provider = LocalFileProvider::new();

        let error = provider
            .copy(
                &source.to_string_lossy(),
                &destination.to_string_lossy(),
                false,
            )
            .expect_err("copy should refuse implicit overwrite");

        assert_eq!(error.code, "destination_exists");
        assert_eq!(
            fs::read_to_string(&destination).expect("read destination"),
            "existing"
        );

        provider
            .copy(
                &source.to_string_lossy(),
                &destination.to_string_lossy(),
                true,
            )
            .expect("copy with overwrite");
        assert_eq!(
            fs::read_to_string(&destination).expect("read overwritten destination"),
            "incoming"
        );

        cleanup(&root);
    }

    #[test]
    fn move_file_requires_explicit_overwrite_for_existing_destination() {
        let root = test_root("move-file-conflict");
        let source = root.join("source.txt");
        let destination = root.join("destination.txt");
        fs::write(&source, "incoming").expect("write source");
        fs::write(&destination, "existing").expect("write destination");
        let provider = LocalFileProvider::new();

        let error = provider
            .move_item(
                &source.to_string_lossy(),
                &destination.to_string_lossy(),
                false,
            )
            .expect_err("move should refuse implicit overwrite");

        assert_eq!(error.code, "destination_exists");
        assert!(source.exists());
        assert_eq!(
            fs::read_to_string(&destination).expect("read destination"),
            "existing"
        );

        provider
            .move_item(
                &source.to_string_lossy(),
                &destination.to_string_lossy(),
                true,
            )
            .expect("move with overwrite");
        assert!(!source.exists());
        assert_eq!(
            fs::read_to_string(&destination).expect("read overwritten destination"),
            "incoming"
        );

        cleanup(&root);
    }

    #[test]
    fn directory_replacement_is_blocked_for_moves() {
        let root = test_root("move-directory-conflict");
        let source = root.join("source");
        let destination = root.join("destination");
        fs::create_dir_all(&source).expect("create source directory");
        fs::create_dir_all(&destination).expect("create destination directory");
        fs::write(source.join("incoming.txt"), "incoming").expect("write source child");
        fs::write(destination.join("existing.txt"), "existing").expect("write destination child");
        let provider = LocalFileProvider::new();

        let error = provider
            .move_item(
                &source.to_string_lossy(),
                &destination.to_string_lossy(),
                true,
            )
            .expect_err("directory replacement should be blocked");

        assert_eq!(error.code, "destination_type_conflict");
        assert!(source.exists());
        assert!(destination.join("existing.txt").exists());

        cleanup(&root);
    }

    #[test]
    fn directory_replacement_is_blocked_for_copies() {
        let root = test_root("copy-directory-conflict");
        let source = root.join("source");
        let destination = root.join("destination");
        fs::create_dir_all(&source).expect("create source directory");
        fs::create_dir_all(&destination).expect("create destination directory");
        fs::write(source.join("incoming.txt"), "incoming").expect("write source child");
        fs::write(destination.join("existing.txt"), "existing").expect("write destination child");
        let provider = LocalFileProvider::new();

        let error = provider
            .copy(
                &source.to_string_lossy(),
                &destination.to_string_lossy(),
                true,
            )
            .expect_err("directory replacement should be blocked");

        assert_eq!(error.code, "destination_type_conflict");
        assert!(source.exists());
        assert!(destination.join("existing.txt").exists());
        assert!(!destination.join("incoming.txt").exists());

        cleanup(&root);
    }
}
