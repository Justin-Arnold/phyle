//! A fresh temporary folder for the backend, copier and transfer tests,
//! removed with everything in it when dropped.

use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};

use crate::paths;

pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// Creates `phyle-test-{label}-…` in the system temp folder.
    pub(crate) fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "phyle-test-{label}-{}-{}",
            std::process::id(),
            paths::nonce(12)
        ));
        fs::create_dir_all(&path).expect("create scratch folder");
        Self(path)
    }

    /// Whether a folder here can be given setgid. The Nix build's sandbox
    /// refuses setuid and setgid bits, so tests of them check this first.
    pub(crate) fn takes_setgid(&self) -> bool {
        use std::os::unix::fs::PermissionsExt;

        let probe = self.0.join(".setgid-probe");
        fs::create_dir_all(&probe).expect("create probe folder");
        let taken = fs::set_permissions(&probe, fs::Permissions::from_mode(0o2775)).is_ok()
            && fs::metadata(&probe).is_ok_and(|meta| meta.permissions().mode() & 0o2000 != 0);
        let _ = fs::remove_dir(&probe);
        if !taken {
            eprintln!(
                "setgid can't be set here, as in the Nix build's sandbox; checking without it"
            );
        }
        taken
    }

    /// `path` as the string the operations under test take.
    pub(crate) fn text(path: &Path) -> String {
        path.to_string_lossy().into_owned()
    }
}

impl Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
