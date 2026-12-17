//! Private backups before changing the database version.
use super::{fail, files, Sql};
use crate::db::{migrate, now_millis};
use rusqlite::Connection;
use std::path::{Path, PathBuf};

pub(super) fn local(path: &Path) -> PathBuf {
    path.with_file_name("backups")
}

fn take(source: &Connection, dir: &Path, create: bool) -> Sql<PathBuf> {
    files::directory(dir, create)?;
    let v = migrate::version(source)?;
    let copy = files::snapshot(source, dir, v, |_| Ok(()))?;
    let hash = files::digest(&copy.0)?;
    let path = dir.join(format!("phyle-{}-v{v}-{hash}.db", now_millis()));
    copy.publish(&path)?;
    if files::digest(&path)? != hash {
        return fail("Backup verification failed.");
    }
    Ok(path)
}

pub(super) fn before(path: &Path, source: &Connection) -> Sql<PathBuf> {
    take(source, &local(path), true)
}
