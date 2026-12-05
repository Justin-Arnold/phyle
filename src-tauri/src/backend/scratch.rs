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
