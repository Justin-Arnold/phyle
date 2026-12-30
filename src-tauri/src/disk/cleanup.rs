//! A review binds each item to the scanned tree and the current mount.
//! A move destination binds to the directory, never its changing contents.
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{hex, inspect, Volumes};
use crate::error::{Error, ErrorKind, Result};
use crate::paths;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum CleanupAction {
    Move,
    Trash,
    Permanent,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize, specta::Type)]
pub struct CheckedPath {
    pub path: String,
    pub stamp: String,
    #[serde(default)]
    pub keep: Option<RetainedCopy>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct RetainedCopy {
    pub path: String,
    pub stamp: String,
}

#[derive(Debug, Clone, Deserialize, Serialize, specta::Type)]
pub struct Cleanup {
    pub action: CleanupAction,
    pub destination: Option<CheckedPath>,
    pub items: Vec<CheckedPath>,
}

fn invalid(message: &str) -> Error {
    Error::new(ErrorKind::InvalidInput, message)
}

pub fn destination(path: &Path) -> Result<CheckedPath> {
    let path = fs::canonicalize(path).map_err(|e| Error::io("Locate destination", path, e))?;
    let md = fs::symlink_metadata(&path).map_err(|e| Error::io("Inspect destination", &path, e))?;
    if !md.is_dir() {
        return Err(invalid("Choose an existing folder."));
    }
    let volumes = Volumes::read()?;
    let mut hash = Sha256::new();
    hash.update(volumes.volume(&path)?.as_bytes());
    hash.update(md.dev().to_le_bytes());
    hash.update(md.ino().to_le_bytes());
    Ok(CheckedPath {
        path: path
            .into_os_string()
            .into_string()
            .map_err(|_| invalid("Unreadable destination name."))?,
        stamp: hex(&hash.finalize()),
        keep: None,
    })
}

// The app has one workspace. Its current protections are independent of
// journal snapshots, including when a paused or interrupted job resumes.
static PROTECTED: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

pub fn protect(paths: Vec<String>) -> Result<()> {
    if !crate::identity::DISK || paths.iter().any(|p| !Path::new(p).is_absolute()) {
        return Err(invalid("Invalid protected location."));
    }
    *PROTECTED.write().unwrap() = paths;
    Ok(())
}

// Hold the reviewed inode through our own unlink. Only advance its
// stamp if exactly one link disappeared and all data fields still match.
pub(crate) struct LinkedFile {
    file: fs::File,
    before: fs::Metadata,
    volume: String,
}

impl LinkedFile {
    fn stamp(volume: &str, md: &fs::Metadata) -> String {
        let mut hash = Sha256::new();
        hash.update(volume.as_bytes());
        hash.update(super::fingerprint(md));
        hex(&Sha256::digest(hash.finalize()))
    }

    pub(crate) fn capture(item: &CheckedPath) -> Option<Self> {
        use std::os::unix::fs::OpenOptionsExt;
        let path = Path::new(&item.path);
        let file = fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_PATH | libc::O_NOFOLLOW)
            .open(path)
            .ok()?;
        let before = file.metadata().ok()?;
        if !before.is_file() || before.nlink() < 2 {
            return None;
        }
        let volume = Volumes::read().ok()?.volume(path).ok()?.to_owned();
        (Self::stamp(&volume, &before) == item.stamp).then_some(Self {
            file,
            before,
            volume,
        })
    }

    pub(crate) fn after_unlink(self) -> Option<String> {
        let after = self.file.metadata().ok()?;
        let before = self.before;
        (after.nlink() + 1 == before.nlink()
            && after.mode() == before.mode()
            && after.len() == before.len()
            && after.uid() == before.uid()
            && after.gid() == before.gid()
            && after.mtime() == before.mtime()
            && after.mtime_nsec() == before.mtime_nsec())
        .then(|| Self::stamp(&self.volume, &after))
    }
}

fn overlaps(path: &Path, protected: &[String]) -> bool {
    protected
        .iter()
        .any(|p| path.starts_with(p) || Path::new(p).starts_with(path))
}

impl Cleanup {
    pub fn check_protection(&self, item: &CheckedPath) -> Result<()> {
        let protected = PROTECTED.read().unwrap();
        if overlaps(Path::new(&item.path), &protected)
            || self
                .target(item)
                .is_some_and(|p| overlaps(Path::new(&p), &protected))
        {
            return Err(
                invalid("This would change a protected library or retained copy.").at(&item.path),
            );
        }
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if self.items.is_empty()
            || (self.action == CleanupAction::Move) != self.destination.is_some()
        {
            return Err(invalid(
                "Choose one action and a single destination for moves.",
            ));
        }
        let paths: HashSet<_> = self.items.iter().map(|p| Path::new(&p.path)).collect();
        if paths.len() != self.items.len()
            || paths.iter().any(|p| {
                !p.is_absolute()
                    || p.file_name().is_none()
                    || p.ancestors().skip(1).any(|parent| paths.contains(parent))
            })
        {
            return Err(invalid("Review overlapping or invalid cleanup paths."));
        }
        for keep in self.items.iter().filter_map(|item| item.keep.as_ref()) {
            let saved = Path::new(&keep.path);
            if !saved.is_absolute()
                || paths
                    .iter()
                    .any(|p| saved.starts_with(p) || p.starts_with(saved))
            {
                return Err(
                    invalid("The selection would affect a copy marked to keep.").at(&keep.path)
                );
            }
        }
        if let Some(dir) = &self.destination {
            let names: HashSet<_> = paths.iter().filter_map(|p| p.file_name()).collect();
            if names.len() != paths.len() {
                return Err(invalid(
                    "Two items would use the same destination name. Move them separately.",
                ));
            }
            let folder = Path::new(&dir.path);
            if !folder.is_absolute() || folder.ancestors().any(|p| paths.contains(p)) {
                return Err(invalid("Choose a destination outside the selection."));
            }
        }
        Ok(())
    }

    pub fn target(&self, item: &CheckedPath) -> Option<String> {
        let name = Path::new(&item.path).file_name()?;
        Some(
            Path::new(&self.destination.as_ref()?.path)
                .join(name)
                .to_str()?
                .to_owned(),
        )
    }

    pub fn check(&self, item: &CheckedPath) -> Result<()> {
        self.recheck(item, None)
    }

    /// After a staged move, only the stage we placed may occupy the target.
    pub fn recheck(&self, item: &CheckedPath, placed: Option<u64>) -> Result<()> {
        self.check_protection(item)?;
        if item.path.contains('�') {
            return Err(invalid("Ambiguous filename. Review it outside cleanup.").at(&item.path));
        }
        let row = inspect(Path::new(&item.path))?;
        if row.protected {
            return Err(
                invalid("Protected, incomplete or unavailable. Review the location.")
                    .at(&item.path),
            );
        }
        if row.path != item.path || row.stamp != item.stamp {
            return Err(
                invalid("The item or its drive changed. Scan again to review it.").at(&item.path),
            );
        }
        if let Some(keep) = &item.keep {
            super::duplicates::verify(item, keep)?;
        }
        if let Some(dir) = &self.destination {
            if destination(Path::new(&dir.path))? != *dir {
                return Err(
                    invalid("The destination or its drive changed. Choose it again.").at(&dir.path),
                );
            }
            let target = self
                .target(item)
                .ok_or_else(|| invalid("Invalid destination."))?;
            let path = Path::new(&target);
            if Volumes::read()?.protected(path) {
                return Err(invalid("The destination is protected.").at(target));
            }
            if let Some(ino) = placed {
                if !fs::symlink_metadata(path).is_ok_and(|m| m.ino() == ino) {
                    return Err(invalid("The copy changed. The original was kept.").at(target));
                }
            } else {
                paths::ensure_free(path, false)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scratch::Scratch;

    #[test]
    fn checks_original_folder_and_mount_but_allows_other_files_to_arrive() {
        let d = Scratch::new("dest");
        fs::create_dir(d.join("out")).unwrap();
        fs::write(d.join("in"), "original").unwrap();
        let row = inspect(&d.join("in")).unwrap();
        let item = CheckedPath {
            path: row.path,
            stamp: row.stamp,
            keep: None,
        };
        let mut batch = Cleanup {
            action: CleanupAction::Move,
            destination: Some(destination(&d.join("out")).unwrap()),
            items: vec![item.clone()],
        };
        batch.validate().unwrap();
        fs::write(d.join("out/other"), "previous move").unwrap();
        batch.check(&item).unwrap();
        fs::rename(d.join("out"), d.join("detached")).unwrap();
        fs::create_dir(d.join("out")).unwrap();
        assert!(batch.check(&item).is_err());
        batch.destination = Some(destination(&d.join("out")).unwrap());
        fs::write(d.join("out/in"), "conflict").unwrap();
        assert!(batch.check(&item).is_err());
        let placed = fs::metadata(d.join("out/in")).unwrap().ino();
        assert!(batch.recheck(&item, Some(placed + 1)).is_err());
        batch.recheck(&item, Some(placed)).unwrap();
        fs::write(d.join("in"), "new content").unwrap();
        assert!(batch.recheck(&item, Some(placed)).is_err());
        batch.items.push(item);
        assert!(batch.validate().is_err());
    }

    #[test]
    fn duplicate_move_destinations_fail_before_execution() {
        let path = |p: &str| CheckedPath {
            path: p.into(),
            stamp: String::new(),
            keep: None,
        };
        let batch = Cleanup {
            action: CleanupAction::Move,
            destination: Some(path("/out")),
            items: vec![path("/a/name"), path("/b/name")],
        };
        assert!(batch.validate().is_err());
    }

    #[test]
    fn protection_blocks_ancestors_and_descendants_only() {
        let roots = vec!["/data/library".to_string()];
        for path in ["/data", "/data/library", "/data/library/sub"] {
            assert!(overlaps(Path::new(path), &roots));
        }
        assert!(!overlaps(Path::new("/data/library2"), &roots));
    }

    #[test]
    fn a_parent_and_its_child_cannot_both_run() {
        let items = ["/tmp/a/b", "/tmp/a"].map(|path| CheckedPath {
            path: path.into(),
            stamp: String::new(),
            keep: None,
        });
        assert!(Cleanup {
            action: CleanupAction::Trash,
            destination: None,
            items: items.to_vec()
        }
        .validate()
        .is_err());
    }
}
