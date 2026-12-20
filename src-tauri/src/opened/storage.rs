//! Small, known-size copies can live in the user's runtime directory.
//! Larger copies and workspaces use the system temporary filesystem.

use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};

const RUNTIME_LIMIT: u64 = 1024 * 1024;

fn uid() -> u32 {
    // SAFETY: geteuid has no preconditions and can't fail.
    unsafe { libc::geteuid() }
}

/// Check the directory itself, never the target of a symlink.
fn owned_mode(path: &Path) -> Option<u32> {
    fs::symlink_metadata(path)
        .ok()
        .filter(|meta| meta.is_dir() && meta.uid() == uid())
        .map(|meta| meta.mode() & 0o777)
}

/// Older releases made readable directories. Only visit them for cleanup
/// and only if another user can't write to them.
pub(super) fn safe_to_sweep(path: &Path) -> bool {
    owned_mode(path).is_some_and(|mode| mode & 0o022 == 0)
}

/// Create one level at a time with private permissions from the start.
/// Never change permissions on a pre-existing path in shared storage.
pub(super) fn ensure(path: &Path) -> Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => Ok(()),
        Err(error)
            if error.kind() == io::ErrorKind::AlreadyExists && owned_mode(path) == Some(0o700) =>
        {
            Ok(())
        }
        Err(error) => Err(Error::io(
            "Unable to create a private temporary folder",
            path,
            error,
        )),
    }
}

/// A copy's own directory must be new, even if a collision is unlikely.
pub(super) fn mkdir(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .mode(0o700)
        .create(path)
        .map_err(|error| Error::io("Unable to create a private temporary folder", path, error))
}

fn runtime(base: PathBuf) -> Option<PathBuf> {
    (base.is_absolute() && owned_mode(&base) == Some(0o700))
        .then(|| base.join(crate::identity::TEMP_ROOT))
}

fn locations() -> (Option<PathBuf>, PathBuf) {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .and_then(runtime);
    let fallback = std::env::temp_dir().join(format!("{}-{}", crate::identity::TEMP_ROOT, uid()));
    (runtime, fallback)
}

pub(super) fn root(size: Option<u64>) -> Result<PathBuf> {
    let (runtime, fallback) = locations();
    choose(size, runtime, fallback)
}

fn choose(size: Option<u64>, runtime: Option<PathBuf>, fallback: PathBuf) -> Result<PathBuf> {
    if matches!(size, Some(..=RUNTIME_LIMIT)) {
        if let Some(path) = runtime.filter(|path| ensure(path).is_ok()) {
            return Ok(path);
        }
    }
    ensure(&fallback)?;
    Ok(fallback)
}

/// Cleanup only visits existing, verified roots.
pub(super) fn roots() -> impl Iterator<Item = PathBuf> {
    let (runtime, fallback) = locations();
    runtime
        .into_iter()
        .chain([fallback])
        .filter(|path| owned_mode(path) == Some(0o700))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scratch::Scratch;
    use std::os::unix::fs::{symlink, PermissionsExt};

    #[test]
    fn only_small_known_sizes_use_the_runtime_directory() {
        let temp = Scratch::new("private-storage");
        let base = temp.join("run");
        let disk = temp.join("disk");
        mkdir(&base).unwrap();
        let pick = |size| choose(size, runtime(base.clone()), disk.clone()).unwrap();
        assert_eq!(
            pick(Some(RUNTIME_LIMIT)),
            base.join(crate::identity::TEMP_ROOT)
        );
        assert!(!disk.exists());
        assert_eq!(pick(Some(RUNTIME_LIMIT + 1)), disk);
        assert_eq!(pick(None), disk);
        assert_eq!(owned_mode(&disk), Some(0o700));
        fs::set_permissions(&base, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(pick(Some(1)), disk);
        assert_eq!(owned_mode(&base), Some(0o755));
    }

    #[test]
    fn unsafe_roots_are_skipped_or_refused_and_never_chmodded() {
        let temp = Scratch::new("private-roots");
        let target = temp.join("target");
        let link = temp.join("link");
        let disk = temp.join("disk");
        mkdir(&target).unwrap();
        symlink(&target, &link).unwrap();
        assert!(runtime(link.clone()).is_none());
        assert_eq!(
            choose(Some(1), Some(link.clone()), disk.clone()).unwrap(),
            disk
        );
        assert!(choose(None, None, link).is_err());
        assert!(mkdir(&disk).is_err(), "an individual copy must be new");
        fs::set_permissions(&disk, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(choose(None, None, disk.clone()).is_err());
        assert_eq!(owned_mode(&disk), Some(0o755));
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
    }
}
