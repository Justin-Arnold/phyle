//! Local path helpers every area uses: the home folder and `~` expansion,
//! checks that a destination may be written, and fresh child names.

use std::fs;
use std::path::{Path, PathBuf};

use rand::distr::{Alphanumeric, SampleString};

use crate::error::{Error, ErrorKind, Result};

/// The user's home folder: `$HOME`, else `$USERPROFILE`, else the current
/// folder.
pub fn home() -> Result<PathBuf> {
    if let Some(home) = std::env::var_os("HOME") {
        return Ok(PathBuf::from(home));
    }

    if let Some(profile) = std::env::var_os("USERPROFILE") {
        return Ok(PathBuf::from(profile));
    }

    std::env::current_dir().map_err(|error| {
        Error::new(
            ErrorKind::Missing,
            format!("Unable to resolve a home directory: {error}"),
        )
    })
}

/// An absolute or home-relative filename may end in whitespace. Only
/// trim free-form input that doesn't already start at one of those roots.
pub fn input(path: &str) -> &str {
    if path.starts_with('/') || path.starts_with("~/") {
        path
    } else {
        path.trim()
    }
}

/// Expands `~` and `~/…` against [`home`]. An empty path means home.
pub fn expand(path: &str) -> Result<PathBuf> {
    let trimmed = input(path);

    if trimmed.is_empty() || trimmed == "~" {
        return home();
    }

    if let Some(rest) = trimmed.strip_prefix("~/") {
        return Ok(home()?.join(rest));
    }

    Ok(PathBuf::from(trimmed))
}

/// Whether anything, a dangling symlink included, exists at `path`.
pub fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(Error::io(
            "Unable to read destination metadata",
            path,
            error,
        )),
    }
}

/// Fails with [`occupied`] when `dest` exists and `overwrite` is off. With
/// `overwrite` on it does not look at `dest` at all.
pub fn ensure_free(dest: &Path, overwrite: bool) -> Result<()> {
    if !overwrite && exists(dest)? {
        return Err(occupied(dest));
    }

    Ok(())
}

/// The error for a destination that already holds an item.
pub fn occupied(dest: &Path) -> Error {
    Error::new(
        ErrorKind::Exists,
        "An item already exists at the destination.",
    )
    .at(dest.to_string_lossy())
}

/// The error for a destination whose type the operation cannot replace.
pub fn wrong_type(dest: &Path) -> Error {
    Error::new(
        ErrorKind::TypeConflict,
        "The existing destination has an incompatible type.",
    )
    .at(dest.to_string_lossy())
}

/// A path in `parent` named `name` that does not exist yet: `name`, else
/// `name-1` … `name-999`, else `name-` and a random suffix. A blank name
/// becomes `item`.
pub fn unique_child(parent: &Path, name: &str) -> PathBuf {
    let clean_name = if name.trim().is_empty() { "item" } else { name };
    let mut candidate = parent.join(clean_name);

    if !candidate.exists() {
        return candidate;
    }

    for index in 1..1000 {
        candidate = parent.join(format!("{clean_name}-{index}"));

        if !candidate.exists() {
            return candidate;
        }
    }

    parent.join(format!("{clean_name}-{}", nonce(8)))
}

/// `len` random letters and digits.
pub fn nonce(len: usize) -> String {
    Alphanumeric.sample_string(&mut rand::rng(), len)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_expand_the_home_folder_and_trim_spaces() {
        let home = home().expect("home folder");

        assert_eq!(expand("/tmp/a ").unwrap(), PathBuf::from("/tmp/a "));
        assert_eq!(expand("~/a ").unwrap(), home.join("a "));
        assert_eq!(expand("").expect("empty"), home);
        assert_eq!(expand("   ").expect("blank"), home);
        assert_eq!(expand("~").expect("tilde"), home);
        assert_eq!(
            expand(" ~/docs/a ").expect("tilde path"),
            home.join("docs/a")
        );
        assert_eq!(
            expand("~other/x").expect("other user"),
            PathBuf::from("~other/x")
        );
        assert_eq!(
            expand("  /tmp/a b  ").expect("absolute"),
            PathBuf::from("/tmp/a b")
        );
        assert_eq!(
            expand("relative").expect("relative"),
            PathBuf::from("relative")
        );
    }

    #[test]
    fn destination_errors_carry_their_kinds_messages_and_paths() {
        let exists = occupied(Path::new("/to/a"));
        assert_eq!(exists.kind, ErrorKind::Exists);
        assert_eq!(exists.message, "An item already exists at the destination.");
        assert_eq!(exists.path.as_deref(), Some("/to/a"));

        let conflict = wrong_type(Path::new("/to/b"));
        assert_eq!(conflict.kind, ErrorKind::TypeConflict);
        assert_eq!(
            conflict.message,
            "The existing destination has an incompatible type."
        );
        assert_eq!(conflict.path.as_deref(), Some("/to/b"));
    }
}
