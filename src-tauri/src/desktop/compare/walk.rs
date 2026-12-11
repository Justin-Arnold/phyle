//! Walking two folder trees side by side and classifying each pair of
//! entries by type, size and modification time, and their contents when
//! asked.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::{Comparison, Difference, Options, Side, Status};

/// The most differences listed; past it the comparison stops, truncated.
const MAX_ENTRIES: usize = 20000;
/// Filesystems keep modification times at different precisions (FAT's is
/// two seconds), so times this close count as the same.
const SAME_TIME_SECS: i64 = 2;

/// What the comparison looks at in an entry. A symlink counts as a file, so
/// it is never followed.
#[derive(Debug, Clone)]
struct Meta {
    is_dir: bool,
    is_link: bool,
    /// `None` for a folder.
    size: Option<u64>,
    modified_at: Option<u64>,
}

impl Meta {
    fn of(metadata: &fs::Metadata) -> Self {
        let is_dir = metadata.is_dir() && !metadata.file_type().is_symlink();

        Self {
            is_dir,
            is_link: metadata.file_type().is_symlink(),
            size: (!is_dir).then_some(metadata.len()),
            modified_at: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|age| age.as_secs()),
        }
    }

    /// How two files compare, or `None` when they match: same size, and
    /// times within the tolerance. Otherwise the newer side, else
    /// [`Status::Differs`].
    fn against(&self, right: &Meta) -> Option<Status> {
        let delta = self
            .modified_at
            .zip(right.modified_at)
            .map(|(left, right)| left as i64 - right as i64);
        let same_time = delta.is_some_and(|delta| delta.abs() <= SAME_TIME_SECS);

        if self.size == right.size && same_time {
            return None;
        }

        Some(match delta {
            Some(delta) if delta > SAME_TIME_SECS => Status::LeftNewer,
            Some(delta) if delta < -SAME_TIME_SECS => Status::RightNewer,
            _ => Status::Differs,
        })
    }

    fn side(&self) -> Side {
        Side {
            size: self.size,
            modified_at: self.modified_at,
            is_dir: self.is_dir,
        }
    }
}

/// A comparison in progress.
pub struct Walk<'a> {
    left_tree: &'a Path,
    right_tree: &'a Path,
    settings: &'a Options,
    found: Comparison,
}

impl<'a> Walk<'a> {
    pub fn new(left_tree: &'a Path, right_tree: &'a Path, settings: &'a Options) -> Self {
        Self {
            left_tree,
            right_tree,
            settings,
            found: Comparison {
                left_root: left_tree.to_string_lossy().into_owned(),
                right_root: right_tree.to_string_lossy().into_owned(),
                ..Comparison::default()
            },
        }
    }

    /// Compares the whole trees.
    pub fn run(mut self) -> Comparison {
        self.folder("", 0);
        self.found
            .entries
            .sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
        self.found
    }

    /// Compares the folder at `relative` on both sides, `depth` levels
    /// down, visiting names in order.
    fn folder(&mut self, relative: &str, depth: usize) {
        if self.found.truncated || depth > self.settings.max_depth {
            return;
        }

        let left = children(
            &below(self.left_tree, relative),
            self.settings.include_hidden,
        );
        let right = children(
            &below(self.right_tree, relative),
            self.settings.include_hidden,
        );
        let names = left.keys().chain(right.keys()).collect::<BTreeSet<_>>();

        for name in names {
            if self.found.truncated {
                return;
            }

            let path = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };

            match (left.get(name), right.get(name)) {
                (Some(left), None) => {
                    self.note(Status::OnlyLeft, &path, name, Some(left), None);
                    self.found.only_left += 1;
                }
                (None, Some(right)) => {
                    self.note(Status::OnlyRight, &path, name, None, Some(right));
                    self.found.only_right += 1;
                }
                (Some(left), Some(right)) if left.is_dir && right.is_dir => {
                    self.folder(&path, depth + 1);
                }
                (Some(left), Some(right)) => {
                    let status = if left.is_dir != right.is_dir {
                        Some(Status::TypeConflict)
                    } else {
                        left.against(right).or_else(|| {
                            (self.settings.compare_contents
                                && !self.same_contents(&path, left, right))
                            .then_some(Status::Differs)
                        })
                    };

                    match status {
                        Some(status) => {
                            self.note(status, &path, name, Some(left), Some(right));
                            self.found.differing += 1;
                        }
                        None => self.found.identical += 1,
                    }
                }
                (None, None) => {}
            }
        }
    }

    /// Whether the files at `relative` hold the same bytes, or the links
    /// there point to the same place. One that can't be read counts as
    /// different.
    fn same_contents(&self, relative: &str, left: &Meta, right: &Meta) -> bool {
        let left_path = below(self.left_tree, relative);
        let right_path = below(self.right_tree, relative);
        match (left.is_link, right.is_link) {
            (true, true) => fs::read_link(&left_path)
                .ok()
                .zip(fs::read_link(&right_path).ok())
                .is_some_and(|(left, right)| left == right),
            (false, false) => same_bytes(&left_path, &right_path).unwrap_or(false),
            _ => false,
        }
    }

    /// Lists a difference, unless the list is full, which truncates it.
    fn note(
        &mut self,
        status: Status,
        path: &str,
        name: &str,
        left: Option<&Meta>,
        right: Option<&Meta>,
    ) {
        if self.found.entries.len() >= MAX_ENTRIES {
            self.found.truncated = true;
            return;
        }

        self.found.entries.push(Difference {
            relative_path: path.to_string(),
            name: name.to_string(),
            is_dir: left.or(right).is_some_and(|meta| meta.is_dir),
            left: left.map(Meta::side),
            right: right.map(Meta::side),
            status,
        });
    }
}

/// Whether two files hold the same bytes, read side by side until they
/// differ.
fn same_bytes(left: &Path, right: &Path) -> io::Result<bool> {
    let mut left = File::open(left)?;
    let mut right = File::open(right)?;
    let mut left_block = vec![0; 64 * 1024];
    let mut right_block = vec![0; 64 * 1024];

    loop {
        let read = fill(&mut left, &mut left_block)?;
        if fill(&mut right, &mut right_block)? != read {
            return Ok(false);
        }
        if left_block[..read] != right_block[..read] {
            return Ok(false);
        }
        if read < left_block.len() {
            return Ok(true);
        }
    }
}

/// Reads into `block` until it's full or the file ends, and returns how
/// much was read.
fn fill(file: &mut File, block: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < block.len() {
        match file.read(&mut block[filled..])? {
            0 => break,
            read => filled += read,
        }
    }
    Ok(filled)
}

/// The entries of `folder` by name, hidden ones only with `include_hidden`.
/// Unreadable folders and entries are left out.
fn children(folder: &Path, include_hidden: bool) -> HashMap<String, Meta> {
    let Ok(entries) = fs::read_dir(folder) else {
        return HashMap::new();
    };

    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();

            if !include_hidden && name.starts_with('.') {
                return None;
            }

            let metadata = fs::symlink_metadata(entry.path()).ok()?;
            Some((name, Meta::of(&metadata)))
        })
        .collect()
}

fn below(root: &Path, relative: &str) -> PathBuf {
    if relative.is_empty() {
        root.to_path_buf()
    } else {
        root.join(relative)
    }
}

#[cfg(test)]
mod tests;
