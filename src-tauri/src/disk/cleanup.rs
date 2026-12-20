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

impl Cleanup {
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
