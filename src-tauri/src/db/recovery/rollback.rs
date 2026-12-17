//! A newer build prepares a database the previous build already knows how to
//! read. The manifest is published last and is valid for one exact pair of files.
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use super::{fail, files, Sql};
use crate::db::{checkpoint_truncate, migrate, Db};

#[derive(Serialize, Deserialize)]
struct Manifest {
    source: usize,
    target: usize,
    source_hash: String,
    copy_hash: String,
    losses: Vec<String>,
}

fn manifest(path: &Path) -> PathBuf {
    path.with_file_name("rollback.json")
}
fn candidate(path: &Path) -> PathBuf {
    path.with_file_name("rollback.db")
}

pub(super) fn invalidate(path: &Path) -> Sql<()> {
    match fs::remove_file(manifest(path)) {
        Ok(()) => files::sync_dir(path.parent().unwrap()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => fail(format!("Cannot retire the old rollback copy. {e}")),
    }
}

impl Db {
    /// Only after a successful drain of the job journal, with the main
    /// connection locked. Later writes also invalidate the source fingerprint.
    pub fn prepare_rollback(&self) -> crate::error::Result<()> {
        self.run(|db| prepare(db, &self.path, migrate::PAIRS))
    }
}

pub(super) fn prepare(db: &Connection, path: &Path, pairs: &[migrate::Pair]) -> Sql<()> {
    invalidate(path)?;
    checkpoint_truncate(db)?;
    let Some(target) = migrate::target(db)? else {
        return Ok(());
    };
    let source = migrate::version(db)?;
    files::standalone(path)?;
    let source_hash = files::digest(path)?;
    let mut losses = Vec::new();
    let copy = files::snapshot(db, path.parent().unwrap(), target, |tx| {
        losses = migrate::reverse(tx, target, pairs)?;
        Ok(())
    })?;
    let copy_hash = files::digest(&copy.0)?;
    let destination = candidate(path);
    files::standalone(&destination)?;
    copy.publish(&destination)?;
    files::standalone(path)?;
    if files::digest(path)? != source_hash {
        return fail("The database changed during shutdown.");
    }
    files::json(
        &manifest(path),
        &Manifest {
            source,
            target,
            source_hash,
            copy_hash,
            losses,
        },
    )
}
