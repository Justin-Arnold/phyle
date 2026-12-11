//! Sizes of files and folders: logical bytes, bytes on disk, and counts by
//! type, locally and on remotes.

use std::collections::HashSet;
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::error::{Error, ErrorKind, Result};
use crate::jobs::{self, JobCtx};
use crate::location::Location;
use crate::model::Progress;
use crate::paths;
use crate::provider::{self, Measured, Role};
use crate::remote::{RemoteRef, Remotes};

/// Progress is reported after every this many entries.
const PROGRESS_EVERY: u64 = 128;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Sizes {
    pub logical_bytes: u64,
    pub disk_bytes: u64,
    pub files: u64,
    pub directories: u64,
    pub symlinks: u64,
    /// Items that couldn't be read.
    pub skipped: u64,
}

impl Sizes {
    /// Both counts added together, saturating.
    fn plus(self, other: Sizes) -> Sizes {
        Sizes {
            logical_bytes: self.logical_bytes.saturating_add(other.logical_bytes),
            disk_bytes: self.disk_bytes.saturating_add(other.disk_bytes),
            files: self.files.saturating_add(other.files),
            directories: self.directories.saturating_add(other.directories),
            symlinks: self.symlinks.saturating_add(other.symlinks),
            skipped: self.skipped.saturating_add(other.skipped),
        }
    }

    /// Every item counted, of any kind.
    fn items(&self) -> u64 {
        self.files
            .saturating_add(self.directories)
            .saturating_add(self.symlinks)
            .saturating_add(self.skipped)
    }
}

impl From<Measured> for Sizes {
    fn from(remote: Measured) -> Self {
        Self {
            logical_bytes: remote.logical_bytes,
            disk_bytes: remote.disk_bytes,
            files: remote.files,
            directories: remote.directories,
            symlinks: remote.symlinks,
            skipped: remote.skipped,
        }
    }
}

/// The total size of `paths`, local and remote, reporting progress to `job`.
pub async fn measure(job: &JobCtx, remotes: &Remotes, paths: Vec<String>) -> Result<Sizes> {
    if paths.is_empty() {
        return Ok(Sizes::default());
    }

    let mut remote = Vec::new();
    let mut local = Vec::new();

    for path in paths {
        if Location::is_archive(&path) {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "Folder size measurement is available for local and remote files and folders only.",
            )
            .at(path));
        }

        match RemoteRef::parse(&path) {
            Some(remote_path) => remote.push(remote_path),
            None => local.push(path),
        }
    }

    let mut sizes = Sizes::default();
    let remote = outermost(remote, |inner, outer| {
        inner.remote == outer.remote && Path::new(&inner.inner).starts_with(&outer.inner)
    });

    if !remote.is_empty() {
        let mut measured = Measured::default();
        for item in remote {
            provider::open_remote(remotes, item, Role::Transfer)
                .await?
                .measure(job, &mut measured, |so_far, at| {
                    job.progress(Progress {
                        processed_bytes: so_far.logical_bytes,
                        processed_entries: so_far.processed_entries,
                        current_path: Some(at.to_string()),
                        ..Progress::default()
                    });
                })
                .await?;
        }
        sizes = sizes.plus(measured.into());
    }

    if local.is_empty() {
        job.progress(Progress {
            processed_bytes: sizes.logical_bytes,
            processed_entries: sizes.items(),
            ..Progress::default()
        });
        return Ok(sizes);
    }

    let roots = local
        .iter()
        .map(|path| paths::expand(path))
        .collect::<Result<Vec<_>>>()?;
    let job = job.clone();
    // The remote items' counts go first, so progress doesn't drop back.
    let before = sizes.clone();
    let local = jobs::blocking(move || {
        walk(
            &job,
            roots,
            |tally, at| tally.report(&job, &before, at),
            |tally, at| {
                if tally.entries % PROGRESS_EVERY == 0 {
                    tally.report(&job, &before, Some(at));
                }
            },
        )
    })
    .await?;

    Ok(sizes.plus(local))
}

/// A local count in progress.
#[derive(Debug, Default)]
struct Tally {
    sizes: Sizes,
    /// Entries looked at so far, readable or not.
    entries: u64,
}

impl Tally {
    /// Reports the count so far, after `before`, what was counted first.
    fn report(&self, job: &JobCtx, before: &Sizes, at: Option<&Path>) {
        job.progress(Progress {
            processed_bytes: before
                .logical_bytes
                .saturating_add(self.sizes.logical_bytes),
            processed_entries: before.items().saturating_add(self.entries),
            current_path: at.map(|path| path.to_string_lossy().into_owned()),
            ..Progress::default()
        });
    }

    fn add_bytes(&mut self, metadata: &Metadata) {
        self.sizes.logical_bytes = self.sizes.logical_bytes.saturating_add(metadata.len());
        self.add_disk(metadata);
    }

    fn add_disk(&mut self, metadata: &Metadata) {
        self.sizes.disk_bytes = self.sizes.disk_bytes.saturating_add(on_disk(metadata));
    }
}

/// The inodes already counted.
#[derive(Default)]
struct Seen {
    folders: HashSet<(u64, u64)>,
    /// Files with more than one hard link.
    linked_files: HashSet<(u64, u64)>,
}

impl Seen {
    /// Whether the folder is new, noting it.
    fn new_folder(&mut self, metadata: &Metadata) -> bool {
        self.folders.insert((metadata.dev(), metadata.ino()))
    }

    /// Whether the file's bytes are still to count: always for a file with
    /// one link, else only for the first of its links met. A file given
    /// twice is counted twice.
    fn new_file(&mut self, metadata: &Metadata) -> bool {
        metadata.nlink() <= 1 || self.linked_files.insert((metadata.dev(), metadata.ino()))
    }
}

/// `roots` without any that is, or lies inside, another one, so nothing
/// given twice or along with a folder holding it is counted twice.
fn outermost<T>(roots: Vec<T>, inside: impl Fn(&T, &T) -> bool) -> Vec<T> {
    let mut kept: Vec<T> = Vec::new();

    for root in roots {
        if kept.iter().any(|outer| inside(&root, outer)) {
            continue;
        }
        kept.retain(|inner| !inside(inner, &root));
        kept.push(root);
    }

    kept
}

/// Counts everything under `roots`, depth first, never following links. A
/// root given twice, or inside another, is counted once, and so is a folder
/// met again. `at_ends` hears the tally before the first entry and after
/// the last; `after_entry` after each entry.
fn walk(
    job: &JobCtx,
    roots: Vec<PathBuf>,
    mut at_ends: impl FnMut(&Tally, Option<&Path>),
    mut after_entry: impl FnMut(&Tally, &Path),
) -> Result<Sizes> {
    let mut tally = Tally::default();
    let roots = outermost(roots, |inner, outer| inner.starts_with(outer));
    let mut pending = roots.into_iter().rev().collect::<Vec<_>>();
    let mut seen = Seen::default();

    at_ends(&tally, None);

    while let Some(path) = pending.pop() {
        job.checkpoint(Some(&path))?;
        tally.entries = tally.entries.saturating_add(1);

        let Ok(metadata) = fs::symlink_metadata(&path) else {
            tally.sizes.skipped = tally.sizes.skipped.saturating_add(1);
            after_entry(&tally, &path);
            continue;
        };
        let kind = metadata.file_type();

        if kind.is_symlink() {
            tally.sizes.symlinks = tally.sizes.symlinks.saturating_add(1);
            tally.add_bytes(&metadata);
        } else if kind.is_file() {
            tally.sizes.files = tally.sizes.files.saturating_add(1);

            if seen.new_file(&metadata) {
                tally.add_bytes(&metadata);
            }
        } else if kind.is_dir() {
            if seen.new_folder(&metadata) {
                tally.sizes.directories = tally.sizes.directories.saturating_add(1);
                tally.add_disk(&metadata);
                let unreadable = list_into(job, &path, &mut pending)?;
                tally.sizes.skipped = tally.sizes.skipped.saturating_add(unreadable);
            }
        } else {
            // A FIFO, socket or device counts as a file.
            tally.sizes.files = tally.sizes.files.saturating_add(1);
            tally.add_bytes(&metadata);
        }

        after_entry(&tally, &path);
    }

    at_ends(&tally, None);
    Ok(tally.sizes)
}

/// Pushes the folder's children onto `pending`. Returns how many couldn't
/// be read: the folder itself, or entries in it.
fn list_into(job: &JobCtx, folder: &Path, pending: &mut Vec<PathBuf>) -> Result<u64> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Ok(1);
    };
    let mut unreadable = 0_u64;

    for entry in entries {
        job.checkpoint(Some(folder))?;

        match entry {
            Ok(entry) => pending.push(entry.path()),
            Err(_) => unreadable = unreadable.saturating_add(1),
        }
    }

    Ok(unreadable)
}

/// Bytes the item takes on disk, from its 512-byte block count.
fn on_disk(metadata: &Metadata) -> u64 {
    metadata.blocks().saturating_mul(512)
}

#[cfg(test)]
mod tests;
