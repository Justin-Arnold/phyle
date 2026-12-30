//! An immutable, depth-first snapshot. A subtree is one contiguous slice.
//! Only the requested rows go to the webview. Nothing is indexed on disk.
use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::drives::mountinfo::Mount;
use crate::error::{Error, ErrorKind, Result};
use crate::paths;

pub mod activity;
pub mod applications;
pub mod cleanup;
pub mod duplicates;
pub mod junk;
pub mod media;
pub mod nix;

#[derive(Default)]
pub struct Scans(Mutex<Option<Active>>, Mutex<Option<(String, Arc<Tree>)>>);

struct Active {
    id: String,
    progress: Arc<Progress>,
}

#[derive(Default)]
pub struct Progress {
    stop: AtomicBool,
    count: AtomicU64,
}

impl Scans {
    pub fn begin(&self, id: String) -> Arc<Progress> {
        let progress = Arc::<Progress>::default();
        if let Some(old) = self.0.lock().unwrap().replace(Active {
            id,
            progress: progress.clone(),
        }) {
            old.progress.stop.store(true, Ordering::Relaxed);
        }
        progress
    }

    pub fn finish(&self, id: &str, tree: Tree) -> Result<Row> {
        let guard = self.0.lock().unwrap();
        guard
            .as_ref()
            .filter(|a| a.id == id && !a.progress.stop.load(Ordering::Relaxed))
            .ok_or_else(expired)?;
        let root = tree.row(0);
        if !root.folder {
            return Err(Error::new(
                ErrorKind::NotAFolder,
                "Choose a folder to scan.",
            ));
        }
        // Keep serving the last snapshot until a replacement has succeeded.
        *self.1.lock().unwrap() = Some((id.to_owned(), Arc::new(tree)));
        Ok(root)
    }

    pub fn progress(&self, id: &str, stop: bool) -> u64 {
        let guard = self.0.lock().unwrap();
        if let Some(active) = guard.as_ref().filter(|a| a.id == id) {
            if stop {
                active.progress.stop.store(true, Ordering::Relaxed)
            }
            active.progress.count.load(Ordering::Relaxed)
        } else {
            0
        }
    }

    pub fn tree(&self, id: &str) -> Result<Arc<Tree>> {
        self.1
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(key, _)| key == id)
            .map(|(_, tree)| tree.clone())
            .ok_or_else(expired)
    }
}

fn expired() -> Error {
    Error::new(ErrorKind::Cancelled, "The scan stopped or was replaced.")
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct DiskRow {
    pub id: u32,
    pub parent: Option<u32>,
    pub path: String,
    pub name: String,
    pub folder: bool,
    pub link: bool,
    pub mount: bool,
    pub hidden: bool,
    pub shared: bool,
    pub skipped: u64,
    pub files: u64,
    pub logical: u64,
    pub disk: u64,
    pub protected: bool,
    pub stamp: String,
}
pub use DiskRow as Row;

#[derive(Serialize, specta::Type)]
pub struct DiskPage {
    pub rows: Vec<Row>,
    pub total: usize,
    pub trail: Vec<Row>,
}

struct Node {
    path: PathBuf,
    parent: Option<usize>,
    end: usize,
    children: Vec<usize>,
    folder: bool,
    link: bool,
    mount: bool,
    hidden: bool,
    shared: bool,
    skipped: u64,
    protected: bool,
    files: u64,
    disk: u64,
    logical: u64,
    stamp: [u8; 32],
}

pub struct Tree(Vec<Node>, Mutex<Option<junk::Snapshot>>);

impl Tree {
    fn row(&self, i: usize) -> Row {
        let n = &self.0[i];
        Row {
            id: i as u32,
            parent: n.parent.map(|p| p as u32),
            name: n
                .path
                .file_name()
                .unwrap_or(n.path.as_os_str())
                .to_string_lossy()
                .into_owned(),
            path: n.path.to_string_lossy().into_owned(),
            folder: n.folder,
            link: n.link,
            mount: n.mount,
            hidden: n.hidden,
            shared: n.shared,
            skipped: n.skipped,
            files: n.files,
            disk: n.disk,
            logical: n.logical,
            protected: n.protected || n.skipped > 0,
            stamp: hex(&n.stamp),
        }
    }
    pub fn page(
        &self,
        folder: u32,
        rank: bool,
        logical: bool,
        hidden: bool,
        offset: usize,
    ) -> Result<DiskPage> {
        let index = folder as usize;
        let root = self.0.get(index).filter(|n| n.folder).ok_or_else(expired)?;
        let mut trail = vec![];
        let mut current = Some(index);
        while let Some(i) = current {
            trail.push(self.row(i));
            current = self.0[i].parent;
        }
        trail.reverse();
        let mut items = Vec::new();
        if rank {
            let mut i = index + 1;
            while i < root.end {
                let n = &self.0[i];
                if !hidden && n.hidden {
                    i = n.end;
                    continue;
                }
                if !n.folder && n.files == 1 && !n.mount && n.skipped == 0 {
                    items.push(i)
                }
                i += 1;
            }
        } else {
            items.extend(
                root.children
                    .iter()
                    .copied()
                    .filter(|&i| hidden || !self.0[i].hidden),
            );
        }
        let total = items.len();
        let size = |i: usize| {
            if logical {
                self.0[i].logical
            } else {
                self.0[i].disk
            }
        };
        let cmp = |&a: &usize, &b: &usize| size(b).cmp(&size(a)).then(a.cmp(&b));
        let end = offset.saturating_add(200).min(total);
        if end < total {
            items.select_nth_unstable_by(end, cmp);
        }
        if offset > 0 && offset < total {
            items[..end].select_nth_unstable_by(offset, cmp);
        }
        let page = &mut items[offset.min(end)..end];
        page.sort_unstable_by(cmp);
        Ok(DiskPage {
            rows: page.iter().map(|&i| self.row(i)).collect(),
            total,
            trail,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write;
        write!(s, "{b:02x}").unwrap();
    }
    s
}

/// Mount identities are only valid for the current boot. A lost connection
/// must not silently turn a share into the empty local directory below it.
pub(crate) struct Volumes {
    mounts: HashMap<PathBuf, (String, bool, bool)>,
    home: Option<PathBuf>,
}

impl Volumes {
    pub(crate) fn read() -> Result<Self> {
        let p = Path::new("/proc/self/mountinfo");
        let table = fs::read_to_string(p).map_err(|e| Error::io("Read mount table", p, e))?;
        let mounts = table
            .lines()
            .filter_map(|line| {
                let m = Mount::parse(line)?;
                let point = PathBuf::from(&m.point);
                let readonly = line
                    .split_whitespace()
                    .nth(5)?
                    .split(',')
                    .any(|s| s == "ro");
                Some((point, (line.to_owned(), m.is_pseudo(), readonly)))
            })
            .collect();
        Ok(Self {
            mounts,
            home: paths::home().ok(),
        })
    }

    pub(crate) fn volume(&self, p: &Path) -> Result<&str> {
        let (line, pseudo, _) = p
            .ancestors()
            .find_map(|dir| self.mounts.get(dir))
            .ok_or_else(|| Error::new(ErrorKind::InvalidPath, "The drive is unavailable."))?;
        if *pseudo && !line.contains(" - tmpfs ") && !line.contains(" - overlay ") {
            return Err(Error::new(
                ErrorKind::Unsupported,
                "This is a virtual filesystem.",
            ));
        }
        Ok(line)
    }

    pub(crate) fn protected(&self, path: &Path) -> bool {
        if self.home.as_deref() == Some(path) || self.mounts.contains_key(path) {
            return true;
        }
        path.ancestors().any(|p| {
            matches!(
                p.to_str(),
                Some(
                    "/nix"
                        | "/usr"
                        | "/proc"
                        | "/etc"
                        | "/dev"
                        | "/sys"
                        | "/boot"
                        | "/bin"
                        | "/sbin"
                        | "/lib"
                        | "/lib64"
                        | "/var/lib"
                        | "/run/current-system"
                )
            ) || p
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with(".phyle-")
                        || name.starts_with(".Trash-")
                        || matches!(
                            name,
                            ".Trash"
                                | "xyz.lab118.phyle"
                                | "xyz.lab118.phyle.disk"
                                | "phyle-remote-open"
                                | "phyle-archive-open"
                        )
                })
                || p.ends_with(".local/share/Trash")
                || p.ends_with(".local/share/phyle-disk")
                || p.ends_with(".local/share/applications/xyz.lab118.phyle.disk.desktop")
                || p.ends_with(".local/share/flatpak")
                || p.ends_with(".local/state/nix/profiles")
                || p.ends_with(".nix-profile")
                || p.ends_with(".local/state/home-manager/gcroots")
        })
    }
}

fn fingerprint(md: &Metadata) -> [u8; 32] {
    let mut hash = Sha256::new();
    for v in [
        md.dev(),
        md.ino(),
        md.mode() as u64,
        md.len(),
        md.mtime() as u64,
        md.mtime_nsec() as u64,
        md.ctime() as u64,
        md.ctime_nsec() as u64,
        md.nlink(),
    ] {
        hash.update(v.to_le_bytes())
    }
    hash.finalize().into()
}

enum Step {
    Visit(PathBuf, Option<usize>),
    Finish(usize),
}

/// Walk without following links. Child hashes include the name so a
/// reviewed directory cannot absorb newly created or renamed files.
pub fn scan(path: &Path, progress: &Progress) -> Result<Tree> {
    scan_on(path, progress, &Volumes::read()?)
}

fn scan_on(path: &Path, progress: &Progress, volumes: &Volumes) -> Result<Tree> {
    let root = if path.components().next_back() == Some(std::path::Component::ParentDir) {
        fs::canonicalize(path).map_err(|e| Error::io("Locate folder", path, e))?
    } else if path == Path::new("/") {
        path.to_owned()
    } else {
        let name = path
            .file_name()
            .ok_or_else(|| Error::new(ErrorKind::InvalidPath, "Select a file or folder."))?;
        let parent = path.parent().unwrap_or(path);
        fs::canonicalize(parent)
            .map_err(|e| Error::io("Locate folder", parent, e))?
            .join(name)
    };
    if root.to_str().is_none() {
        return Err(Error::new(
            ErrorKind::InvalidPath,
            "This location cannot be represented as a UTF-8 path.",
        ));
    }
    let volume = volumes.volume(&root)?;
    let root_dev = fs::symlink_metadata(&root)
        .map_err(|e| Error::io("Inspect", &root, e))?
        .dev();
    let ro = root
        .ancestors()
        .find_map(|p| volumes.mounts.get(p))
        .is_some_and(|m| m.2);
    let mut nodes: Vec<Node> = vec![];
    let mut pending = vec![Step::Visit(root, None)];
    // Two adjacent visits to a shared inode overlap only up to their
    // lowest common ancestor. Each subtree still needs its own full size.
    let mut previous = HashMap::<(u64, u64), usize>::new();
    let mut discounts = HashMap::<usize, (u64, u64)>::new();
    while let Some(step) = pending.pop() {
        if progress.stop.load(Ordering::Relaxed) {
            return Err(expired());
        }
        let (path, parent) = match step {
            Step::Visit(p, parent) => (p, parent),
            Step::Finish(id) => {
                let mut hash = Sha256::new();
                hash.update(nodes[id].stamp);
                for &child in &nodes[id].children {
                    let n = &nodes[child];
                    let name = n.path.file_name().unwrap_or_default().as_encoded_bytes();
                    hash.update((name.len() as u64).to_le_bytes());
                    hash.update(name);
                    hash.update(n.stamp);
                }
                nodes[id].stamp = hash.finalize().into();
                nodes[id].end = nodes.len();
                if let Some((disk, logical)) = discounts.remove(&id) {
                    nodes[id].disk = nodes[id].disk.saturating_sub(disk);
                    nodes[id].logical = nodes[id].logical.saturating_sub(logical);
                }
                if let Some(parent) = nodes[id].parent {
                    let (ancestors, last) = nodes.split_at_mut(id);
                    let n = &last[0];
                    let a = &mut ancestors[parent];
                    a.files += n.files;
                    a.skipped += n.skipped;
                    a.protected |= n.protected;
                    a.disk = a.disk.saturating_add(n.disk);
                    a.logical = a.logical.saturating_add(n.logical);
                }
                continue;
            }
        };
        progress.count.fetch_add(1, Ordering::Relaxed);
        let mount = parent.is_some() && volumes.mounts.contains_key(&path);
        let md = if mount {
            None
        } else {
            fs::symlink_metadata(&path).ok()
        };
        let mount = mount || md.as_ref().is_some_and(|m| m.dev() != root_dev);
        let folder = mount || md.as_ref().is_some_and(|m| m.is_dir());
        let link = md.as_ref().is_some_and(|m| m.is_symlink());
        let file = md.as_ref().is_some_and(|m| m.is_file());
        let shared = file && md.as_ref().unwrap().nlink() > 1;
        let id = nodes.len();
        if shared {
            let m = md.as_ref().unwrap();
            if let Some(last) = previous.insert((m.dev(), m.ino()), id) {
                let mut ancestor = parent;
                while let Some(i) = ancestor {
                    if last >= i {
                        let discount = discounts.entry(i).or_default();
                        discount.0 += m.blocks() * 512;
                        discount.1 += m.len();
                        break;
                    }
                    ancestor = nodes[i].parent;
                }
            }
        }
        if let Some(p) = parent {
            nodes[p].children.push(id)
        }
        let mut skipped = u64::from((!mount && md.is_none()) || path.to_str().is_none());
        pending.push(Step::Finish(id));
        if folder && !mount {
            match fs::read_dir(&path) {
                Ok(entries) => {
                    let mut children = vec![];
                    for entry in entries {
                        if progress.stop.load(Ordering::Relaxed) {
                            return Err(expired());
                        }
                        match entry {
                            Ok(e) => children.push(e.path()),
                            Err(_) => skipped += 1,
                        }
                    }
                    children.sort_unstable();
                    pending.extend(children.into_iter().rev().map(|p| Step::Visit(p, Some(id))));
                }
                Err(_) => skipped += 1,
            }
        }
        let mut hash = Sha256::new();
        hash.update(volume.as_bytes());
        if let Some(m) = &md {
            hash.update(fingerprint(m));
        }
        let protected = mount
            || ro
            || (!folder && !link && !file)
            || path.to_str().is_none()
            || volumes.protected(&path);
        let hidden = path
            .file_name()
            .is_some_and(|n| n.as_encoded_bytes().starts_with(b"."));
        nodes.push(Node {
            path,
            parent,
            end: id + 1,
            children: vec![],
            folder,
            link,
            mount,
            hidden,
            shared,
            skipped,
            protected,
            files: u64::from(file),
            disk: md
                .as_ref()
                .filter(|_| !mount)
                .map_or(0, |m| m.blocks() * 512),
            logical: md
                .as_ref()
                .filter(|_| !mount && !folder)
                .map_or(0, Metadata::len),
            stamp: hash.finalize().into(),
        });
    }
    Ok(Tree(nodes, Mutex::default()))
}

pub fn inspect(path: &Path) -> Result<Row> {
    Ok(scan(path, &Progress::default())?.row(0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scratch::Scratch;

    #[test]
    fn ranks_across_subtrees_and_counts_links_once() {
        let d = Scratch::new("disk");
        fs::create_dir(d.join(".private")).unwrap();
        fs::write(d.join(".private/two"), vec![42; 8192]).unwrap();
        fs::hard_link(d.join(".private/two"), d.join("alias")).unwrap();
        fs::File::create(d.join("vm"))
            .unwrap()
            .set_len(1 << 30)
            .unwrap();
        std::os::unix::fs::symlink(&*d, d.join("link")).unwrap();
        let tree = scan(&d, &Progress::default()).unwrap();
        let root = tree.row(0);
        assert_eq!(root.files, 3);
        assert_eq!(root.logical, (1 << 30) + 8192 + d.as_os_str().len() as u64);
        let page = tree.page(0, true, true, true, 0).unwrap();
        assert_eq!(page.rows[0].name, "vm");
        assert!(page.rows[1].shared && page.rows[2].shared);
        let visible = tree.page(0, true, false, false, 0).unwrap();
        assert_eq!(visible.total, 2);
        assert_eq!(visible.rows[0].name, "alias");
        assert_eq!(
            tree.page(1, true, true, true, 0).unwrap().rows[0].name,
            "two"
        );
        assert!(tree.page(0, true, true, true, 800).unwrap().rows.is_empty());
    }

    #[test]
    fn scan_resolves_parent_components_without_stripping_trailing_dots() {
        let d = Scratch::new("parent-scan");
        fs::create_dir(d.join("literal..")).unwrap();
        let tree = scan(&d.join("literal.."), &Progress::default()).unwrap();
        assert_eq!(tree.row(0).name, "literal..");
        let parent = scan(&d.join("literal../.."), &Progress::default()).unwrap();
        assert_eq!(
            parent.row(0).path,
            fs::canonicalize(&*d).unwrap().display().to_string()
        );
    }

    #[test]
    fn hard_links_count_once_per_subtree() {
        let d = Scratch::new("local-shares");
        for dir in ["a", "b"] {
            fs::create_dir(d.join(dir)).unwrap();
        }
        fs::write(d.join("a/x"), "bytes").unwrap();
        fs::hard_link(d.join("a/x"), d.join("b/y")).unwrap();
        fs::hard_link(d.join("a/x"), d.join("b/z")).unwrap();
        let tree = scan(&d, &Progress::default()).unwrap();
        assert_eq!(tree.row(0).logical, 5);
        assert!(tree
            .page(0, false, true, true, 0)
            .unwrap()
            .rows
            .iter()
            .all(|r| r.logical == 5));
    }

    #[test]
    fn a_failed_scan_keeps_the_previous_tree_and_invalid_paths_cannot_redirect() {
        use std::os::unix::ffi::OsStrExt;
        let d = Scratch::new("exact-root");
        let odd = d.join(std::ffi::OsStr::from_bytes(b"qq\xff"));
        fs::create_dir_all(odd.join("sub")).unwrap();
        fs::create_dir_all(d.join("qq�/sub")).unwrap();
        std::os::unix::fs::symlink(&odd, d.join("via")).unwrap();
        let scans = Scans::default();
        let a = scans.begin("a".into());
        scans.finish("a", scan(&d, &a).unwrap()).unwrap();
        let b = scans.begin("b".into());
        assert!(scan(&d.join("via/sub"), &b).is_err());
        let old = scans.tree("a").unwrap();
        let index = old.0.iter().position(|n| n.path == odd).unwrap();
        let blocked = old.row(index);
        assert!(blocked.protected && blocked.skipped > 0);
        let valid = old.0.iter().position(|n| n.path == d.join("qq�")).unwrap();
        assert_eq!(blocked.path, old.row(valid).path);
        assert_eq!(old.row(valid).skipped, 0);
    }

    #[test]
    fn nested_changes_invalidate_the_parent() {
        let d = Scratch::new("review");
        fs::create_dir(d.join("folder")).unwrap();
        fs::write(d.join("folder/file"), "a").unwrap();
        let a = inspect(&d).unwrap();
        assert_eq!(a.stamp, inspect(&d).unwrap().stamp);
        fs::write(d.join("folder/file"), "other").unwrap();
        assert_ne!(a.stamp, inspect(&d).unwrap().stamp);
        fs::write(d.join("folder/.phyle-move-x.tmp"), "data").unwrap();
        assert!(inspect(&d).unwrap().protected);
    }

    #[test]
    fn disconnected_mount_cannot_substitute_its_underlying_directory() {
        let d = Scratch::new("mount");
        let share = d.join("mounted");
        fs::create_dir(&share).unwrap();
        let path = share.join("entry");
        fs::write(&path, "same data").unwrap();
        let mut mounted = Volumes::read().unwrap();
        mounted.mounts.insert(
            share.clone(),
            (
                "101 2 0:42 / /mnt/share rw - cifs //server/share rw".into(),
                false,
                false,
            ),
        );
        let progress = Progress::default();
        let parent = scan_on(&d, &progress, &mounted).unwrap();
        assert!(parent.row(1).mount && parent.row(0).protected);
        assert_eq!(parent.row(0).files, 0);
        let network = scan_on(&share, &progress, &mounted).unwrap();
        let before = network.row(1);
        assert_eq!(before.files, 1);
        let action = cleanup::Cleanup {
            action: cleanup::CleanupAction::Trash,
            destination: None,
            items: vec![cleanup::CheckedPath {
                path: before.path,
                stamp: before.stamp,
                keep: None,
            }],
        };
        assert!(action.check(&action.items[0]).is_err());
        assert!(path.exists());
    }

    #[test]
    #[ignore = "manual scan benchmark"]
    fn large_scan_and_cancellation() {
        use std::time::Instant;
        let d = Scratch::new("large-scan");
        for i in 0..100 {
            let dir = d.join(i.to_string());
            fs::create_dir(&dir).unwrap();
            for j in 0..500 {
                fs::File::create(dir.join(j.to_string())).unwrap();
            }
        }
        let started = Instant::now();
        let tree = scan(&d, &Progress::default()).unwrap();
        let first = tree.page(0, true, true, true, 0).unwrap();
        assert_eq!((first.total, first.rows.len()), (50_000, 200));
        let status = fs::read_to_string("/proc/self/status").unwrap();
        eprintln!(
            "First page in {:?}, {}",
            started.elapsed(),
            status
                .lines()
                .find(|s| s.starts_with("VmHWM"))
                .unwrap_or_default()
        );
        let progress = Progress::default();
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| scan(&d, &progress));
            while progress.count.load(Ordering::Relaxed) < 100 && !worker.is_finished() {
                std::thread::yield_now();
            }
            let stopped = Instant::now();
            progress.stop.store(true, Ordering::Relaxed);
            assert!(worker.join().unwrap().is_err());
            eprintln!("Cancelled in {:?}", stopped.elapsed());
        });
    }

    #[test]
    fn cancelled_or_superseded_scans_cannot_publish() {
        let d = Scratch::new("stop");
        let scans = Scans::default();
        let a = scans.begin("first".into());
        let b = scans.begin("second".into());
        assert!(scan(&d, &a).is_err());
        let tree = scan(&d, &b).unwrap();
        scans.progress("second", true);
        assert!(scans.finish("second", tree).is_err());
    }
}
