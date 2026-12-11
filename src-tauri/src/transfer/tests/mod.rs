mod archived;
mod local;
mod remote;
mod report;
mod sort;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::affected::{Before, Snapshot};
use super::remote_runner::{RemoteItem, Route};
use super::BatchItem;
use crate::backend::scratch::Scratch;
use crate::copier::Symlinks;
use crate::error::{Error, ErrorKind};
use crate::model::{ItemReport, ItemStatus};
use crate::remote::{RemoteConfig, RemoteRef, Remotes};

const ARCHIVE_ITEM: &str = "archive:///srv/pack.zip!/docs/readme.txt";

fn transfer(from: &str, to: &str) -> BatchItem {
    BatchItem {
        from: from.to_string(),
        to: to.to_string(),
        overwrite: false,
        symlink_mode: Symlinks::Preserve,
    }
}

fn remote(uri: &str) -> RemoteRef {
    RemoteRef::parse(uri).expect("remote path parses")
}

fn any_error() -> Error {
    Error::new(ErrorKind::Io, "failed")
}

fn before(source: &Option<Snapshot>, destination: &Option<Snapshot>) -> Before {
    Before {
        source: source.clone(),
        destination: destination.clone(),
    }
}

/// Remotes with one `fs` remote, `test`, rooted at `root`.
fn fs_remotes(root: &Path) -> Remotes {
    let remotes = Remotes::default();
    remotes
        .register(RemoteConfig {
            id: "test".to_string(),
            name: "Test".to_string(),
            scheme: "fs".to_string(),
            root: Some(Scratch::text(root)),
            options: HashMap::new(),
        })
        .expect("fs remote should register");
    remotes
}

fn upload_task(index: usize, from: PathBuf, to: &str, label: &str) -> RemoteItem {
    RemoteItem {
        index,
        route: Route::Up {
            from: from.clone(),
            to: remote(to),
            symlinks: Symlinks::Preserve,
        },
        overwrite: false,
        from: Scratch::text(&from),
        to: to.to_string(),
        label: label.to_string(),
    }
}

fn assert_archive_read_only(outcome: &ItemReport, index: usize, path: &str) {
    assert_eq!(outcome.index, index);
    assert_eq!(outcome.status, ItemStatus::Failed);
    assert!(!outcome.affected);
    assert_eq!(outcome.errors.len(), 1);
    assert_eq!(outcome.errors[0].kind, ErrorKind::ReadOnly);
    assert_eq!(
        outcome.errors[0].message,
        "Archive browsing is read-only. Copy items out of the archive instead."
    );
    assert_eq!(outcome.errors[0].path.as_deref(), Some(path));
}
