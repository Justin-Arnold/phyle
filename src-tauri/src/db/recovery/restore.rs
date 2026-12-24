//! Explicit recovery from a historical backup. Never replay an old job or
//! keyring cleanup against today's files. The original backup stays read-only.
use super::{backups::Backup, check_schema, fail, files, rollback, Context, Sql};
use crate::db::{location, migrate, query::with_tx};
use rusqlite::Connection;
use std::fs::{self, File};
use std::path::{Path, PathBuf};

pub(super) fn interrupted(path: &Path) -> bool {
    path.with_file_name("restore.pending").exists()
}

fn history_only(db: &Connection) -> Sql<()> {
    with_tx(db, "Cannot prepare restored history", |tx| {
        tx.execute_batch(
            "DELETE FROM secret_cleanup;
            DELETE FROM journal_items;
            UPDATE journal SET request=NULL,cursor=NULL,as_root=0,
            status=CASE WHEN status='cancelling' THEN 'cancelled'
                   WHEN status IN ('queued','running','pausing','paused') THEN 'interrupted'
                   ELSE status END,
            finished_at=COALESCE(finished_at,updated_at),
            dismissed_at=COALESCE(dismissed_at,updated_at)
            WHERE kind='job';",
        )
        .ctx("Cannot disable old jobs")?;
        migrate::clear_target(tx)
    })
}

pub(super) fn inspect(path: PathBuf) -> Sql<Backup> {
    let copy = Backup::parse(path).ok_or_else(|| {
        super::Fault::Store("Select a Phyle migration backup with its original filename.".into())
    })?;
    if files::digest(&copy.path)? != copy.hash {
        return fail("Backup checksum mismatch. Choose another backup.");
    }
    files::standalone(&copy.path)?;
    let conn = files::read_only(&copy.path)?;
    files::verify(&conn, copy.version)?;
    check_schema(&conn, copy.version)?;
    Ok(copy)
}

/// A corrupt store may be impossible to open with SQLite. Keep its original
/// bytes and journals together, outside automatic retention. A durable marker
/// prevents normal startup between detaching the journals and switching files.
fn preserve(path: &Path, dir: &Path) -> Sql<()> {
    files::directory(dir, true)?;
    for part in std::iter::once(path.to_owned()).chain(files::sidecars(path)) {
        if !part
            .try_exists()
            .ctx("Cannot inspect the existing database")?
        {
            continue;
        }
        if !part
            .symlink_metadata()
            .ctx("Cannot inspect database file")?
            .is_file()
        {
            return fail(format!("Expected a regular file at {}", part.display()));
        }
        let dest = dir.join(part.file_name().unwrap());
        fs::copy(&part, &dest).ctx("Cannot preserve the current database")?;
        File::open(&dest)
            .and_then(|f| f.sync_all())
            .ctx("Cannot sync preserved files")?;
        if files::digest(&part)? != files::digest(&dest)? {
            return fail("Database changed while copying. Close Phyle and try again.");
        }
    }
    files::sync_dir(dir)
}

pub(super) fn install(path: &Path, backup: &Backup) -> Sql<PathBuf> {
    let Some(_lock) = location::claim(path)? else {
        return fail("Quit Phyle before restoring a backup.");
    };
    let selected = inspect(backup.path.clone())?;
    if selected.hash != backup.hash || selected.path == path {
        return fail("The selected file changed.");
    }
    let parent = path.parent().unwrap();
    let source = files::read_only(&selected.path)?;
    let temp = files::snapshot(&source, parent, migrate::CURRENT, |copy| {
        check_schema(copy, selected.version)?;
        migrate::upgrade(copy)?;
        check_schema(copy, migrate::CURRENT)?;
        history_only(copy)
    })?;
    drop(source);
    if files::digest(&selected.path)? != selected.hash {
        return fail("The backup changed during recovery.");
    }
    let kept = parent.join(format!(
        "before-restore-{}-{}",
        crate::db::now_millis(),
        files::id()
    ));
    preserve(path, &kept)?;
    rollback::invalidate(path)?;
    let pending = path.with_file_name("restore.pending");
    files::json(&pending, &kept)?;
    for side in files::sidecars(path) {
        if kept.join(side.file_name().unwrap()).exists() {
            fs::remove_file(&side).ctx("Cannot detach the old SQLite journal")?;
        }
    }
    temp.publish(path)?;
    super::reopen(path)?;
    fs::remove_file(&pending).ctx("Cannot complete recovery")?;
    files::sync_dir(parent)?;
    Ok(kept)
}
