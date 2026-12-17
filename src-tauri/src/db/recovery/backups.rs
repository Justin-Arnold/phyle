//! Private backups before changing the database version.
use super::{fail, files, Context, Sql};
use crate::db::{migrate, now_millis};
use rusqlite::Connection;
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn local(path: &Path) -> PathBuf {
    path.with_file_name("backups")
}

#[derive(Debug, Clone)]
pub(super) struct Backup {
    pub path: PathBuf,
    pub created: i64,
    pub hash: String,
}

impl Backup {
    pub(super) fn parse(path: PathBuf) -> Option<Self> {
        let stem = path
            .file_name()?
            .to_str()?
            .strip_prefix("phyle-")?
            .strip_suffix(".db")?;
        let mut parts = stem.split('-');
        let created = parts.next()?.parse().ok()?;
        parts.next()?.strip_prefix('v')?.parse::<usize>().ok()?;
        let hash = parts.next()?.to_owned();
        if parts.next().is_some()
            || hash.len() != 64
            || !hash.bytes().all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        Some(Self {
            path,
            created,
            hash,
        })
    }
}

pub(super) fn list(path: &Path) -> (Vec<Backup>, Vec<String>) {
    let folders = [local(path)];
    let mut warnings = Vec::new();
    let mut copies = vec![];
    for dir in folders {
        if dir == local(path) && !dir.exists() {
            continue;
        }
        let found = files::directory(&dir, false)
            .and_then(|_| fs::read_dir(&dir).ctx(format!("Cannot read {}", dir.display())));
        match found {
            Ok(entries) => {
                for entry in entries.flatten() {
                    if let Some(copy) = Backup::parse(entry.path()) {
                        copies.push(copy);
                    }
                }
            }
            Err(f) => warnings.push(f.at(path).message),
        }
    }
    copies.sort_by(|a, b| b.created.cmp(&a.created).then(a.path.cmp(&b.path)));
    (copies, warnings)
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

/// Only prune completed, unmodified snapshots in the active managed folders.
pub(super) fn prune(path: &Path, latest: &Path, limit: u32) {
    if limit == 0 {
        return;
    }
    let (copies, warnings) = list(path);
    if !warnings.is_empty() {
        return;
    }
    let mut keep = limit - 1;
    for copy in copies {
        if copy.path == latest {
            continue;
        }
        if !files::digest(&copy.path).is_ok_and(|hash| hash == copy.hash) {
            continue;
        }
        if keep > 0 {
            keep -= 1;
            continue;
        }
        if let Err(e) = fs::remove_file(&copy.path) {
            eprintln!("phyle: cannot prune {}: {e}", copy.path.display());
        }
    }
}
