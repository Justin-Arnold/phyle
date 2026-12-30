//! Exact comparisons are local to a search. An incomplete subtree can
//! contribute verified files, but never a whole-folder match.
use super::{scan, Progress, Row, Tree, Volumes};
use crate::error::{Error, ErrorKind, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::Path;
use std::sync::atomic::Ordering;

type Hash = [u8; 32];

/// Independent from the Explorer so comparing never replaces its scan.
#[derive(Default)]
pub struct Comparisons {
    pub progress: super::Scans,
    pub report: std::sync::Mutex<Option<(String, DuplicateReport)>>,
}

impl Comparisons {
    pub fn page(&self, id: &str, offset: usize) -> Result<DuplicateReport> {
        let guard = self.report.lock().unwrap();
        let (_, report) = guard
            .as_ref()
            .filter(|(key, _)| key == id)
            .ok_or_else(super::expired)?;
        Ok(DuplicateReport {
            total: report.total,
            groups: report
                .groups
                .iter()
                .skip(offset)
                .take(100)
                .cloned()
                .collect(),
            overlaps: if offset == 0 {
                report.overlaps.clone()
            } else {
                vec![]
            },
            skipped: if offset == 0 {
                report.skipped.clone()
            } else {
                vec![]
            },
        })
    }
}

#[derive(Clone, Serialize, specta::Type)]
pub struct DuplicateCopy {
    pub item: Row,
    pub library: bool,
    pub modified: i64,
    pub drive: String,
    pub identity: String,
}

#[derive(Clone, Serialize, specta::Type)]
pub struct DuplicateGroup {
    pub copies: Vec<DuplicateCopy>,
}

#[derive(Clone, Serialize, specta::Type)]
pub struct FolderOverlap {
    pub left: String,
    pub right: String,
    pub common: Vec<(String, String)>,
    pub unique: Vec<String>,
    pub incomplete: bool,
}

#[derive(Clone, Serialize, specta::Type)]
pub struct DuplicateReport {
    pub groups: Vec<DuplicateGroup>,
    pub overlaps: Vec<FolderOverlap>,
    pub skipped: Vec<String>,
    pub total: usize,
}

fn changed() -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        "One of the copies changed. Compare again.",
    )
}

/// Reject a file swapped for a link, device, FIFO or different file during comparison.
fn hash_file(
    path: &Path,
    expected: Hash,
    volumes: &Volumes,
    progress: &Progress,
) -> Result<(Hash, u64, u64, i64)> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(|e| Error::io("Open for comparison", path, e))?;
    let meta = file.metadata().map_err(|_| changed())?;
    let mut stamp = Sha256::new();
    stamp.update(volumes.volume(path)?.as_bytes());
    stamp.update(super::fingerprint(&meta));
    if !meta.is_file() || Hash::from(Sha256::digest(stamp.finalize())) != expected {
        return Err(changed());
    }
    let mut hash = Sha256::new();
    let mut buffer = vec![0_u8; 128 * 1024];
    loop {
        if progress.stop.load(Ordering::Relaxed) {
            return Err(super::expired());
        }
        let n = file
            .read(&mut buffer)
            .map_err(|e| Error::io("Read for comparison", path, e))?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    let after = fs::symlink_metadata(path).map_err(|_| changed())?;
    if super::fingerprint(&after) != super::fingerprint(&meta) {
        return Err(changed());
    }
    Ok((hash.finalize().into(), meta.dev(), meta.ino(), meta.mtime()))
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Content {
    UniqueLength(u64),
    Digest(Hash),
}

struct Root {
    tree: Tree,
    library: bool,
    contents: BTreeMap<Content, Vec<usize>>,
    incomplete: bool,
}

impl Root {
    fn compare(&self, other: &Self) -> FolderOverlap {
        let mut common = Vec::new();
        let mut unique = Vec::new();
        for (hash, left) in &self.contents {
            let right = other
                .contents
                .get(hash)
                .map(Vec::as_slice)
                .unwrap_or_default();
            for (i, &a) in left.iter().enumerate() {
                let path = self.tree.row(a).path;
                if let Some(&b) = right.get(i) {
                    common.push((path, other.tree.row(b).path));
                } else {
                    unique.push(path);
                }
            }
        }
        for (hash, right) in &other.contents {
            let count = self.contents.get(hash).map_or(0, Vec::len);
            unique.extend(right.iter().skip(count).map(|&i| other.tree.row(i).path));
        }
        FolderOverlap {
            left: self.tree.row(0).path,
            right: other.tree.row(0).path,
            common,
            unique,
            incomplete: self.incomplete || other.incomplete,
        }
    }
}

pub fn search(
    folders: Vec<String>,
    libraries: Vec<String>,
    progress: &Progress,
) -> Result<DuplicateReport> {
    if folders.is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "Choose a folder to search.",
        ));
    }
    let mut roots: Vec<Root> = Vec::new();
    let mut skipped = vec![];
    let mut sizes = HashMap::<u64, usize>::new();
    for (path, library) in folders
        .into_iter()
        .map(|f| (f, false))
        .chain(libraries.into_iter().map(|f| (f, true)))
    {
        let tree = scan(&crate::paths::expand(&path)?, progress)?;
        let base = &tree.0[0];
        if !base.folder
            || roots.iter().any(|r| {
                base.path.starts_with(&r.tree.0[0].path) || r.tree.0[0].path.starts_with(&base.path)
            })
        {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Choose separate, non-overlapping folders.",
            ));
        }
        for n in &tree.0 {
            if !n.folder && n.files == 1 {
                *sizes.entry(n.logical).or_default() += 1;
            }
        }
        let incomplete = base.skipped > 0;
        roots.push(Root {
            tree,
            library,
            contents: BTreeMap::new(),
            incomplete,
        });
    }
    let volumes = Volumes::read()?;
    let mut matches = HashMap::<(bool, Hash), Vec<DuplicateCopy>>::new();
    for root in &mut roots {
        let mut hashes: Vec<Option<Hash>> = vec![None; root.tree.0.len()];
        for (i, n) in root.tree.0.iter().enumerate().rev() {
            if progress.stop.load(Ordering::Relaxed) {
                return Err(super::expired());
            }
            if n.skipped > 0
                || n.mount
                || n.link
                || n.path.to_str().is_none()
                || (!n.folder && n.files != 1)
            {
                if !n.folder || n.mount || n.skipped > 0 {
                    skipped.push(root.tree.row(i).path);
                }
                root.incomplete = true;
                continue;
            }
            let (hash, dev, ino, modified) = if n.folder {
                if n.children
                    .iter()
                    .any(|&id| hashes[id].is_none() || root.tree.0[id].shared)
                {
                    continue;
                }
                let mut hash = Sha256::new();
                for &id in &n.children {
                    let child = &root.tree.0[id];
                    let name = child.path.file_name().unwrap().as_encoded_bytes();
                    hash.update([u8::from(child.folder)]);
                    hash.update((name.len() as u64).to_le_bytes());
                    hash.update(name);
                    hash.update(hashes[id].unwrap());
                }
                let Ok(meta) = fs::symlink_metadata(&n.path) else {
                    root.incomplete = true;
                    skipped.push(root.tree.row(i).path);
                    continue;
                };
                (hash.finalize().into(), meta.dev(), meta.ino(), meta.mtime())
            } else if sizes[&n.logical] == 1 {
                // A unique length rules out every other file and every
                // whole-folder match containing this file. No read needed.
                root.contents
                    .entry(Content::UniqueLength(n.logical))
                    .or_default()
                    .push(i);
                continue;
            } else {
                match hash_file(&n.path, n.stamp, &volumes, progress) {
                    Ok(file) => file,
                    Err(e) if e.kind == ErrorKind::Cancelled => return Err(e),
                    Err(_) => {
                        skipped.push(root.tree.row(i).path);
                        root.incomplete = true;
                        continue;
                    }
                }
            };
            hashes[i] = Some(hash);
            if !n.folder {
                root.contents
                    .entry(Content::Digest(hash))
                    .or_default()
                    .push(i);
            }
            if n.folder && n.files == 0 {
                continue;
            }
            let mut item = root.tree.row(i);
            item.protected |= root.library || item.shared;
            matches
                .entry((n.folder, hash))
                .or_default()
                .push(DuplicateCopy {
                    item,
                    library: root.library,
                    modified,
                    drive: dev.to_string(),
                    identity: format!("{dev}-{ino}"),
                });
        }
    }
    let mut groups: Vec<_> = matches
        .into_values()
        .filter(|copies| {
            copies.len() > 1
                && copies.iter().any(|c| !c.library)
                && copies
                    .iter()
                    .map(|c| &c.identity)
                    .collect::<HashSet<_>>()
                    .len()
                    > 1
        })
        .map(|mut copies| {
            copies.sort_by(|a, b| a.item.path.cmp(&b.item.path));
            DuplicateGroup { copies }
        })
        .collect();
    groups.sort_by(|a, b| {
        b.copies[0]
            .item
            .logical
            .cmp(&a.copies[0].item.logical)
            .then_with(|| a.copies[0].item.path.cmp(&b.copies[0].item.path))
    });
    let mut overlaps = vec![];
    for (i, a) in roots.iter().enumerate() {
        for b in &roots[i + 1..] {
            if !a.library || !b.library {
                overlaps.push(a.compare(b));
            }
        }
    }
    Ok(DuplicateReport {
        total: groups.len(),
        groups,
        overlaps,
        skipped,
    })
}

/// Reopen both copies, including every member of a folder, on the
/// originally reviewed mounts. Names below the two roots must agree.
pub(super) fn verify(
    item: &super::cleanup::CheckedPath,
    keep: &super::cleanup::RetainedCopy,
) -> Result<()> {
    let progress = Progress::default();
    let left = scan(Path::new(&item.path), &progress)?;
    let right = scan(Path::new(&keep.path), &progress)?;
    let a = left.row(0);
    let b = right.row(0);
    if a.path != item.path
        || b.path != keep.path
        || a.stamp != item.stamp
        || b.stamp != keep.stamp
        || a.skipped != 0
        || b.skipped != 0
        || left.0.len() != right.0.len()
        || a.files == 0
    {
        return Err(changed());
    }
    let volumes = Volumes::read()?;
    for (x, y) in left.0.iter().zip(&right.0) {
        if x.link
            || y.link
            || x.mount
            || y.mount
            || x.folder != y.folder
            || x.path.strip_prefix(&left.0[0].path).ok()
                != y.path.strip_prefix(&right.0[0].path).ok()
        {
            return Err(changed());
        }
        if !x.folder {
            let (hx, dx, ix, _) = hash_file(&x.path, x.stamp, &volumes, &progress)?;
            let (hy, dy, iy, _) = hash_file(&y.path, y.stamp, &volumes, &progress)?;
            if hx != hy || (dx, ix) == (dy, iy) {
                return Err(changed());
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scratch::Scratch;
    #[test]
    fn refuses_a_lost_keeper_and_a_selection_that_contains_it() {
        use super::super::cleanup::{CheckedPath, Cleanup, CleanupAction, RetainedCopy};
        let d = Scratch::new("retain");
        fs::create_dir(d.join("backup")).unwrap();
        fs::write(d.join("backup/a"), "a").unwrap();
        fs::write(d.join("candidate"), "a").unwrap();
        let source = super::super::inspect(&d.join("candidate")).unwrap();
        let saved = super::super::inspect(&d.join("backup/a")).unwrap();
        let entry = CheckedPath {
            path: source.path,
            stamp: source.stamp,
            keep: Some(RetainedCopy {
                path: saved.path,
                stamp: saved.stamp,
            }),
        };
        let mut batch = Cleanup {
            action: CleanupAction::Trash,
            destination: None,
            items: vec![entry.clone()],
        };
        batch.check(&entry).unwrap();
        batch.items.push(CheckedPath {
            path: d.join("backup").to_string_lossy().into_owned(),
            stamp: String::new(),
            keep: None,
        });
        assert!(batch.validate().is_err());
        fs::rename(d.join("backup"), d.join("offline")).unwrap();
        assert!(batch.check(&entry).is_err());
        assert!(d.join("candidate").exists());
    }
    #[test]
    fn recognizes_identical_trees_and_distinguishes_rearranged_files() {
        let d = Scratch::new("duplicates");
        for folder in ["original", "copy", "partial"] {
            fs::create_dir(d.join(folder)).unwrap();
        }
        for file in ["original/a", "copy/a", "partial/b"] {
            fs::write(d.join(file), "same").unwrap();
        }
        fs::write(d.join("partial/unique"), "diff").unwrap();
        let path = |name: &str| d.join(name).to_str().unwrap().to_owned();
        let result = search(
            vec![path("copy"), path("partial")],
            vec![path("original")],
            &Progress::default(),
        )
        .unwrap();
        assert_eq!(result.groups.len(), 2);
        assert!(result
            .groups
            .iter()
            .all(|g| g.copies.iter().any(|c| c.library && c.item.protected)));
        let overlap = &result.overlaps[0];
        assert_eq!(overlap.common.len(), 1);
        assert_eq!(overlap.unique, vec![path("partial/unique")]);
        assert!(!overlap.incomplete);
    }
    #[test]
    fn linked_names_are_not_backups_and_links_do_not_complete_a_tree() {
        let d = Scratch::new("linked");
        fs::write(d.join("one"), "data").unwrap();
        fs::hard_link(d.join("one"), d.join("two")).unwrap();
        for dir in ["a", "b"] {
            fs::create_dir(d.join(dir)).unwrap();
            fs::hard_link(d.join("one"), d.join(dir).join("name")).unwrap();
        }
        std::os::unix::fs::symlink(d.join("missing"), d.join("link")).unwrap();
        let result = search(
            vec![d.to_str().unwrap().into()],
            vec![],
            &Progress::default(),
        )
        .unwrap();
        assert!(result.groups.is_empty());
        assert_eq!(result.skipped.len(), 1);
    }
}
