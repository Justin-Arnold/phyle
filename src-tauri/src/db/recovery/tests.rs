//! Backup and recovery tests use a private data folder per test.
use super::*;
use crate::db::Db;
use std::fs;
use std::os::unix::fs::PermissionsExt;

struct Profile(PathBuf);
impl Profile {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("phyle-upgrade-{}", files::id()));
        files::directory(&dir, true).unwrap();
        Self(dir.join("phyle.db"))
    }
    fn open(&self) -> Db {
        Db::open_scratch(self.0.clone()).unwrap()
    }
    fn dir(&self) -> &Path {
        self.0.parent().unwrap()
    }
    fn raw(&self) -> Connection {
        Connection::open(&self.0).unwrap()
    }
}
impl Drop for Profile {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(self.dir());
    }
}

#[test]
fn disconnected_destination_requires_a_choice_and_local_fallback_is_temporary() {
    let p = Profile::new();
    let db = p.open();
    let drive = p.dir().join("drive");
    fs::create_dir(&drive).unwrap();
    db.set_backup_settings(Some(drive.display().to_string()), 5)
        .unwrap();
    let dest = backups::folder(&p.0);
    fs::rename(&drive, p.dir().join("unmounted")).unwrap();
    drop(db);
    let owner = p.open();
    let source = p.raw();
    assert!(backups::before(&p.0, &source, |_| Choice::Cancel).is_err());
    assert!(!drive.exists());
    let file = backups::before(&p.0, &source, |_| Choice::Local).unwrap();
    assert!(file.starts_with(backups::local(&p.0)));
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert_eq!(backups::list(&p.0).0.len(), 1);
    assert_eq!(owner.backup_settings().unwrap().keep, 5);
    assert_eq!(backups::folder(&p.0), dest);
    fs::rename(p.dir().join("unmounted"), drive).unwrap();
    let backup = backups::before(&p.0, &source, SILENT.fallback).unwrap();
    assert!(backup.starts_with(dest));
    assert_eq!(backups::list(&p.0).0.len(), 2);
}

#[test]
fn retention_only_removes_own_verified_files_after_success() {
    let p = Profile::new();
    let db = p.open();
    db.set_backup_settings(None, 1).unwrap();
    let source = p.raw();
    let first = backups::before(&p.0, &source, SILENT.fallback).unwrap();
    let other = first.with_file_name("manual.db");
    fs::write(&other, b"mine").unwrap();
    source.execute("DELETE FROM bookmarks", []).unwrap();
    let next = backups::before(&p.0, &source, SILENT.fallback).unwrap();
    assert!(first.exists());
    backups::prune(&p.0, &next);
    assert!(!first.exists());
    assert!(other.exists() && next.exists());
    db.set_backup_settings(None, 0).unwrap();
    source.execute("DELETE FROM bookmark_groups", []).unwrap();
    let last = backups::before(&p.0, &source, SILENT.fallback).unwrap();
    backups::prune(&p.0, &last);
    assert!(next.exists());
}

#[test]
fn unversioned_settings_are_backed_up() {
    let p = Profile::new();
    p.raw()
        .execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        INSERT INTO meta VALUES ('ui:settings', '{}');",
        )
        .unwrap();
    drop(p.open());
    let file = backups::list(&p.0).0.pop().unwrap().path;
    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let saved = files::read_only(&file).unwrap();
    files::verify(&saved, 0).unwrap();
    assert_eq!(
        crate::db::query::meta_get(&saved, "ui:settings")
            .unwrap()
            .as_deref(),
        Some("{}")
    );
}
#[test]
fn v2_upgrade_creates_a_standalone_backup_before_changing_anything() {
    let p = Profile::new();
    let source = p.raw();
    for sql in &migrate::UPGRADES[..2] {
        source.execute_batch(sql).unwrap();
    }
    source
        .execute_batch("PRAGMA user_version=2; INSERT INTO meta VALUES ('a','b');")
        .unwrap();
    drop(source);
    drop(p.open());
    let copy = backups::list(&p.0).0.pop().unwrap();
    files::verify(&files::read_only(&copy.path).unwrap(), 2).unwrap();
    assert_eq!(migrate::version(&p.raw()).unwrap(), 3);
}

#[test]
fn retry_uses_the_original_destination_when_it_returns() {
    let p = Profile::new();
    let db = p.open();
    let drive = p.dir().join("drive");
    fs::create_dir(&drive).unwrap();
    db.set_backup_settings(Some(drive.display().to_string()), 3)
        .unwrap();
    let dest = backups::folder(&p.0);
    fs::rename(&drive, p.dir().join("unmounted")).unwrap();
    let backup = backups::before(&p.0, &p.raw(), |_| {
        fs::rename(p.dir().join("unmounted"), &drive).unwrap();
        Choice::Retry
    })
    .unwrap();
    assert!(backup.starts_with(dest));
}
