//! Copying a symlink as a link: the same target, at the new path.

use std::fs;
use std::io;
use std::path::Path;

use super::stage::{self, StagedReplace};
use crate::error::{Error, Result};
use crate::paths;

/// Copies link `from` to `to`. With `overwrite`, the new link is made beside
/// `to` and put over it by a rename, so `to` is never missing in between.
pub(super) fn copy_link(from: &Path, to: &Path, overwrite: bool) -> Result<()> {
    copy_link_with(from, to, overwrite, |staged, to| {
        stage::commit(staged, to, overwrite)
    })
}

/// [`copy_link`], placing a replacement with `rename`.
pub(super) fn copy_link_with<R>(from: &Path, to: &Path, overwrite: bool, rename: R) -> Result<()>
where
    R: FnOnce(&Path, &Path) -> io::Result<()>,
{
    paths::ensure_free(to, overwrite)?;

    let target = fs::read_link(from)
        .map_err(|error| Error::io("Unable to read symbolic link", from, error))?;

    if !overwrite {
        return make_link(&target, to);
    }

    let stage = StagedReplace::new(to)?;
    make_link(&target, stage.path())?;
    stage.finish_using(to, rename)
}

fn make_link(target: &Path, link: &Path) -> Result<()> {
    std::os::unix::fs::symlink(target, link)
        .map_err(|error| Error::io("Unable to create symbolic link", link, error))
}
