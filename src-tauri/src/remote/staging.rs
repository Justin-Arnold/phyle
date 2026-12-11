//! Local copies of remote items, for work that can only run on local files:
//! archiving, extracting, running a custom tool.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::error::{Error, Result};
use crate::jobs::TransferControl;
use crate::paths;
use crate::remote::{RemoteRef, Remotes};

/// A temporary folder that is deleted, with everything in it, when dropped.
pub struct Workspace {
    path: PathBuf,
}

impl Workspace {
    /// Creates `<temp>/phyle-<label>/<pid>-<nanos>`.
    pub fn new(label: &str) -> Result<Self> {
        Ok(Self {
            path: create_temp_folder(label)?,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A fresh path in the workspace for an item called `name`.
    pub fn child(&self, name: &str) -> PathBuf {
        paths::unique_child(&self.path, name)
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// Downloads every remote path in `paths` into `workspace` and returns the
/// list with each remote path replaced by its local copy. Local paths pass
/// through unchanged.
pub async fn stage_sources(
    remotes: &Remotes,
    paths: &[String],
    workspace: &Workspace,
    ctl: &TransferControl,
) -> Result<Vec<String>> {
    let mut staged_paths = Vec::with_capacity(paths.len());

    for path in paths {
        let Some(remote_path) = RemoteRef::parse(path) else {
            staged_paths.push(path.clone());
            continue;
        };
        let target = workspace.child(&leaf_name(&remote_path, "remote-item"));
        remotes
            .download_with(remote_path, &target, true, ctl)
            .await?;
        staged_paths.push(target.to_string_lossy().into_owned());
    }

    Ok(staged_paths)
}

/// Creates `<temp>/phyle-<label>/<pid>-<nanos>` and leaves it in place.
pub fn create_temp_folder(label: &str) -> Result<PathBuf> {
    let path = std::env::temp_dir()
        .join(format!("phyle-{label}"))
        .join(format!(
            "{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
    fs::create_dir_all(&path)
        .map_err(|error| Error::io("Unable to create temporary workspace", &path, error))?;
    Ok(path)
}

/// The last component of a remote path, or `fallback` for the remote's root.
pub fn leaf_name(path: &RemoteRef, fallback: &str) -> String {
    path.inner
        .trim_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(fallback)
        .to_string()
}

/// Joins two remote object paths with one `/`, ignoring empty sides.
pub fn join(parent: &str, child: &str) -> String {
    let parent = parent.trim_matches('/');
    let child = child.trim_matches('/');

    if parent.is_empty() {
        child.to_string()
    } else if child.is_empty() {
        parent.to_string()
    } else {
        format!("{parent}/{child}")
    }
}
