//! Backup destinations and retention are available before opening SQLite.
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use super::{fail, files, Context, Fault, Sql};
use crate::db::{migrate, now_millis, Db};
use crate::error::{Error, Result};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Preferences {
    folder: Option<PathBuf>,
    keep: u32,
    profile: String,
}

#[derive(Clone, Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BackupSettings {
    pub folder: Option<String>,
    pub local_folder: String,
    /// Zero means keep all.
    pub keep: u32,
}

fn settings_file(path: &Path) -> PathBuf {
    path.with_file_name("backups.json")
}
pub(super) fn local(path: &Path) -> PathBuf {
    path.with_file_name("backups")
}

impl Preferences {
    fn load(path: &Path) -> Sql<Self> {
        let bytes = match fs::read(settings_file(path)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Ok(Self {
                    folder: None,
                    keep: 3,
                    profile: files::id(),
                })
            }
            Err(e) => return fail(format!("Cannot read backup settings. {e}")),
        };
        let prefs: Self = serde_json::from_slice(&bytes).ctx("Cannot parse backup settings")?;
        if prefs.profile.len() != 32
            || !prefs.profile.bytes().all(|c| c.is_ascii_hexdigit())
            || prefs.folder.as_ref().is_some_and(|p| !p.is_absolute())
        {
            return fail("Invalid backup settings.");
        }
        Ok(prefs)
    }

    fn view(&self, path: &Path) -> BackupSettings {
        BackupSettings {
            folder: self
                .folder
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned()),
            local_folder: local(path).to_string_lossy().into_owned(),
            keep: self.keep,
        }
    }

    /// Only create the unique subfolder at selection time. Recreating a missing
    /// mount point on the host disk during an upgrade would hide a missing drive.
    fn destination(&self, path: &Path) -> PathBuf {
        self.folder.as_ref().map_or_else(
            || local(path),
            |dir| dir.join(format!("phyle-{}", self.profile)),
        )
    }

    fn save(&self, path: &Path) -> Sql<()> {
        files::json(&settings_file(path), self)
    }
}

impl Db {
    pub fn backup_settings(&self) -> Result<BackupSettings> {
        Preferences::load(&self.path)
            .map(|p| p.view(&self.path))
            .map_err(|f| f.at(&self.path))
    }

    pub fn set_backup_settings(&self, folder: Option<String>, keep: u32) -> Result<BackupSettings> {
        if !self.owns_store() {
            return Err(Error::new(
                crate::error::ErrorKind::Db,
                "Another Phyle owns this database.",
            ));
        }
        self.run(|_| {
            let mut prefs = Preferences::load(&self.path)?;
            let next = folder.map(PathBuf::from);
            if next != prefs.folder {
                if let Some(dir) = &next {
                    if !dir.is_absolute() || !dir.is_dir() {
                        return fail("Choose an existing folder on a mounted drive.");
                    }
                    prefs.folder = Some(dir.canonicalize().ctx("Cannot resolve backup folder")?);
                    files::directory(&prefs.destination(&self.path), true)?;
                } else {
                    prefs.folder = None;
                }
            }
            prefs.keep = keep;
            prefs.save(&self.path)?;
            Ok(prefs.view(&self.path))
        })
    }
}

#[derive(Debug, Clone)]
pub(super) struct Backup {
    pub path: PathBuf,
    pub version: usize,
    pub created: i64,
    pub hash: String,
}

impl Backup {
    pub fn label(&self) -> String {
        let time = gtk::glib::DateTime::from_unix_local(self.created / 1000)
            .and_then(|d| d.format("%Y-%m-%d %H:%M:%S"))
            .map(|s| s.to_string())
            .unwrap_or_else(|_| self.created.to_string());
        format!(
            "{time}   ·   V{}   ·   {}",
            self.version,
            self.path.parent().unwrap().display()
        )
    }

    pub(super) fn parse(path: PathBuf) -> Option<Self> {
        let stem = path
            .file_name()?
            .to_str()?
            .strip_prefix("phyle-")?
            .strip_suffix(".db")?;
        let mut parts = stem.split('-');
        let created = parts.next()?.parse().ok()?;
        let version = parts.next()?.strip_prefix('v')?.parse().ok()?;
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
            version,
            hash,
        })
    }
}

pub(super) fn folder(path: &Path) -> PathBuf {
    Preferences::load(path)
        .map(|p| p.destination(path))
        .unwrap_or_else(|_| local(path))
}

/// Find one-time local copies even if the preferred drive is disconnected.
pub(super) fn list(path: &Path) -> (Vec<Backup>, Vec<String>) {
    let mut folders = vec![local(path)];
    let mut warnings = Vec::new();
    match Preferences::load(path) {
        Ok(prefs) if prefs.folder.is_some() => folders.push(prefs.destination(path)),
        Err(f) => warnings.push(f.at(path).message),
        _ => {}
    }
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

#[derive(Debug, PartialEq)]
pub(super) enum Choice {
    Retry,
    Local,
    Cancel,
}

pub(super) fn before(
    path: &Path,
    source: &Connection,
    mut ask: impl FnMut(&str) -> Choice,
) -> Sql<PathBuf> {
    loop {
        let result = Preferences::load(path)
            .and_then(|p| take(source, &p.destination(path), p.folder.is_none()));
        match result {
            Ok(saved) => return Ok(saved),
            Err(fault) => {
                let reason = fault.at(path);
                match ask(&reason.message) {
                    Choice::Retry => continue,
                    Choice::Local => return take(source, &local(path), true),
                    Choice::Cancel => {
                        return Err(Fault::Other(Error::new(
                            crate::error::ErrorKind::Cancelled,
                            format!("Migration cancelled. {}", reason.message),
                        )))
                    }
                }
            }
        }
    }
}

/// Only prune completed, unmodified snapshots in the active managed folders.
pub(super) fn prune(path: &Path, latest: &Path) {
    let Ok(prefs) = Preferences::load(path) else {
        return;
    };
    if prefs.keep == 0 {
        return;
    }
    let (copies, warnings) = list(path);
    if !warnings.is_empty() {
        return;
    }
    let mut keep = prefs.keep - 1;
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
