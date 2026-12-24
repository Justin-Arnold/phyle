//! Private files, consistent SQLite snapshots and atomic publication.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::{fail, Context, Sql};
use crate::db::migrate;
use rusqlite::{
    backup::{Backup, StepResult},
    Connection, OpenFlags,
};
use sha2::{Digest, Sha256};

pub(super) fn id() -> String {
    format!("{:032x}", rand::random::<u128>())
}

pub(super) fn directory(dir: &Path, create: bool) -> Sql<()> {
    if create {
        match fs::DirBuilder::new().mode(0o700).create(dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => {
                return fail(format!("Cannot create {}. {e}", dir.display()))
            }
            _ => {}
        }
    }
    let m = fs::symlink_metadata(dir).ctx(format!("Cannot access {}", dir.display()))?;
    if !m.is_dir() || m.mode() & 0o077 != 0 || m.uid() != unsafe { libc::geteuid() } {
        return fail(format!(
            "{} must be a private folder owned by you.",
            dir.display()
        ));
    }
    Ok(())
}

pub(super) fn sync_dir(path: &Path) -> Sql<()> {
    File::open(path)
        .and_then(|f| f.sync_all())
        .ctx("Cannot sync the database folder")
}

pub(super) fn digest(path: &Path) -> Sql<String> {
    let mut file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ctx(format!("Cannot read {}", path.display()))?;
    if !file.metadata().ctx("Cannot inspect database")?.is_file() {
        return fail("Expected a regular file.");
    }
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash).ctx("Cannot verify the database file")?;
    Ok(format!("{:x}", hash.finalize()))
}

pub(super) struct Temp(pub PathBuf);

impl Temp {
    pub fn new(dir: &Path) -> Sql<Self> {
        let path = dir.join(format!(".phyle-{}.tmp", id()));
        let file = OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o600)
            .open(&path)
            .ctx(format!("Cannot write in {}", dir.display()))?;
        let temp = Self(path);
        if file.metadata().ctx("Cannot check permissions")?.mode() & 0o077 != 0 {
            return fail("Cannot make the backup private on this drive.");
        }
        Ok(temp)
    }

    pub fn publish(&self, path: &Path) -> Sql<()> {
        File::open(&self.0)
            .and_then(|f| f.sync_all())
            .ctx("Cannot sync the new file")?;
        fs::rename(&self.0, path).ctx(format!("Cannot install {}", path.display()))?;
        sync_dir(path.parent().unwrap())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        for sidecar in sidecars(&self.0) {
            let _ = fs::remove_file(sidecar);
        }
    }
}

pub(super) fn json(path: &Path, value: &impl serde::Serialize) -> Sql<()> {
    let temp = Temp::new(path.parent().unwrap())?;
    let mut f = OpenOptions::new()
        .write(true)
        .open(&temp.0)
        .ctx("Cannot open metadata")?;
    serde_json::to_writer_pretty(&mut f, value).ctx("Cannot write metadata")?;
    f.write_all(b"\n").ctx("Cannot finish metadata")?;
    temp.publish(path)
}

pub(super) fn sidecars(path: &Path) -> [PathBuf; 3] {
    ["-wal", "-shm", "-journal"].map(|suffix| {
        let mut name = path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    })
}

pub(super) fn standalone(path: &Path) -> Sql<()> {
    for side in sidecars(path) {
        if side.try_exists().ctx("Cannot check SQLite journals")?
            && side.metadata().ctx("Cannot inspect SQLite journal")?.len() > 0
            && !side.as_os_str().as_encoded_bytes().ends_with(b"-shm")
        {
            return fail(
                "There are pending SQLite writes. Reopen the last working Phyle and quit cleanly.",
            );
        }
    }
    Ok(())
}

pub(super) fn read_only(path: &Path) -> Sql<Connection> {
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )
    .ctx(format!("Cannot open {}", path.display()))?;
    db.execute_batch("PRAGMA trusted_schema=OFF;")
        .ctx("Cannot read database")?;
    Ok(db)
}

pub(super) fn verify(db: &Connection, version: usize) -> Sql<()> {
    if migrate::version(db)? != version || !migrate::has_table(db, "meta")? {
        return fail("This is not the expected Phyle database.");
    }
    let check: String = db
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .ctx("Cannot verify database")?;
    if check != "ok"
        || db
            .prepare("PRAGMA foreign_key_check")
            .ctx("Cannot check references")?
            .exists([])
            .ctx("Cannot verify references")?
    {
        return fail(format!("The database did not pass verification. {check}"));
    }
    Ok(())
}

/// SQLite's backup API includes committed WAL pages even before a checkpoint.
pub(super) fn snapshot(
    source: &Connection,
    dir: &Path,
    version: usize,
    change: impl FnOnce(&Connection) -> Sql<()>,
) -> Sql<Temp> {
    let temp = Temp::new(dir)?;
    let mut copy = Connection::open(&temp.0).ctx("Cannot open a private copy")?;
    let result = Backup::new(source, &mut copy)
        .and_then(|b| b.step(-1))
        .ctx("Cannot copy the database")?;
    if !matches!(result, StepResult::Done) {
        return fail("Database busy. Try again after writes finish.");
    }
    copy.execute_batch(
        "PRAGMA trusted_schema=OFF;
         PRAGMA journal_mode=DELETE;
         PRAGMA foreign_keys=ON;
         PRAGMA secure_delete=ON;",
    )
    .ctx("Cannot prepare the copy")?;
    change(&copy)?;
    verify(&copy, version)?;
    drop(copy);
    standalone(&temp.0)?;
    Ok(temp)
}
