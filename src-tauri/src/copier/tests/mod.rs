mod batch;
mod parallel;
mod settle;
mod stage;
mod staged;

use std::fs;
use std::path::{Path, PathBuf};

use super::{copy_all, CopyItem, Symlinks};
use crate::backend::scratch::Scratch;
use crate::error::{Error, ErrorKind, Result};

fn item(from: &Path, to: &Path, overwrite: bool, symlinks: Symlinks) -> CopyItem {
    CopyItem {
        from: Scratch::text(from),
        to: Scratch::text(to),
        overwrite,
        symlinks,
        stage: None,
        placing: None,
    }
}

/// A plain item: no overwrite, symlinks kept as links.
fn plain(from: &Path, to: &Path) -> CopyItem {
    item(from, to, false, Symlinks::Preserve)
}

/// An item for `name` in `root`, which doesn't exist, bound for `name-copy`.
fn missing(root: &Path, name: &str) -> CopyItem {
    plain(&root.join(name), &root.join(format!("{name}-copy")))
}

fn copy_plain(from: &Path, to: &Path) -> Result<()> {
    copy_all(&[plain(from, to)], |_| {}, |_| Ok(()))
}

fn cancelled_at(path: &Path) -> Error {
    Error::new(ErrorKind::Cancelled, "The file operation was cancelled.").at(Scratch::text(path))
}

/// The hidden `.phyle-…` items in `folder`.
fn stages(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .expect("read test folder")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".phyle-"))
        .map(|entry| entry.path())
        .collect()
}

/// A tree whose broken symlink, followed, is the one file that fails to copy.
fn tree_with_a_broken_link(src: &Path) {
    fs::create_dir_all(src.join("sub")).expect("nested src");
    fs::write(src.join("a.txt"), "a").expect("a");
    fs::write(src.join("b.txt"), "b").expect("b");
    fs::write(src.join("sub/c.txt"), "c").expect("c");
    std::os::unix::fs::symlink("/no/such/target-xyz", src.join("broken")).expect("symlink");
}

fn assert_good_files_copied(dst: &Path) {
    assert_eq!(
        fs::read_to_string(dst.join("a.txt")).expect("a copied"),
        "a"
    );
    assert_eq!(
        fs::read_to_string(dst.join("b.txt")).expect("b copied"),
        "b"
    );
    assert_eq!(
        fs::read_to_string(dst.join("sub/c.txt")).expect("nested copied"),
        "c"
    );
}
