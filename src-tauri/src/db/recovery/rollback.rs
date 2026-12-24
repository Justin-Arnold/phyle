//! A newer build prepares a database the previous build already knows how to
//! read. The manifest is published last and is valid for one exact pair of files.
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

use super::{backups, fail, files, Context, Fault, Prompts, Sql};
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

impl Manifest {
    fn check(&self, path: &Path, copy: &Path) -> Sql<()> {
        files::standalone(path)?;
        files::standalone(copy)?;
        if files::digest(path)? != self.source_hash || files::digest(copy)? != self.copy_hash {
            return fail(
                "The rollback copy is out of date. Reopen the newer Phyle and quit cleanly.",
            );
        }
        Ok(())
    }
}

pub(super) fn activate(path: &Path, db: Connection, source: usize, ask: &Prompts) -> Sql<PathBuf> {
    if !manifest(path).exists() {
        return fail("The app store was written by a newer version of Phyle.");
    }
    let plan: Manifest =
        serde_json::from_slice(&fs::read(manifest(path)).ctx("Cannot read rollback details")?)
            .ctx("Invalid rollback details")?;
    if plan.source != source || plan.target != migrate::CURRENT {
        return fail(format!(
            "This copy restores V{} from V{}. It cannot restore V{}.",
            plan.target,
            plan.source,
            migrate::CURRENT
        ));
    }
    let copy = candidate(path);
    plan.check(path, &copy)?;
    {
        let checked = files::read_only(&copy)?;
        files::verify(&checked, plan.target)?;
        super::check_schema(&checked, plan.target)?;
    }
    let backup = backups::before(path, &db, ask.fallback)?;
    if !plan.losses.is_empty()
        && !(ask.downgrade)(&format!(
            "Downgrade V{source} to V{}?\n\n{}\n\nFull backup saved at\n{}",
            plan.target,
            plan.losses.join("\n"),
            backup.display()
        ))
    {
        return Err(Fault::Other(crate::error::Error::new(
            crate::error::ErrorKind::Cancelled,
            "Downgrade cancelled.",
        )));
    }
    drop(db);
    plan.check(path, &copy)?;
    invalidate(path)?;
    fs::rename(copy, path).ctx("Cannot install rollback copy")?;
    files::sync_dir(path.parent().unwrap())?;
    Ok(backup)
}
