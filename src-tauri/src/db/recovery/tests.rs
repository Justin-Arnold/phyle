//! Simulate future builds with extra steps.
use super::*;
use crate::db::{location, migrate::Pair, Db};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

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

fn future_steps(extra: &[Pair]) -> Vec<Pair> {
    [migrate::PAIRS, extra].concat()
}

#[test]
fn group_shortcuts_round_trip_with_one_preferred_entry_per_path() {
    let db = Connection::open_in_memory().unwrap();
    migrate::apply(&db, &[]).unwrap();
    db.execute_batch(
        "INSERT INTO bookmark_groups VALUES
        ('a','A',2,1,1),('b','Zulu',1,1,1),('c','beta',1,1,1);
        INSERT INTO bookmarks VALUES ('a1','a','Label','/path','custom','blue',5,6,7,1);",
    )
    .unwrap();
    migrate::upgrade(&db).unwrap();
    assert_eq!(migrate::target(&db).unwrap(), Some(3));
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM bookmarks WHERE group_id='a' AND name='Label'
         AND icon='custom' AND color='blue' AND position=5 AND is_file=1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    assert_eq!(migrate::PAIRS[0].losses.unwrap()(&db).unwrap(), None);
    assert!(db.execute(
        "INSERT INTO bookmarks SELECT 'other',group_id,name,path,icon,color,1,1,1,1 FROM bookmarks",
        [],
    ).is_err());
    db.execute_batch(
        "INSERT INTO bookmarks VALUES
        ('f1','favorites','F','/path','file',NULL,0,1,1,1),
        ('a2','a','A','/second','folder',NULL,0,1,1,0),
        ('c2','c','C','/second','folder',NULL,0,1,1,0),
        ('b2','b','B','/second','folder',NULL,0,1,1,0);",
    )
    .unwrap();
    let losses = migrate::reverse(&db, 3, migrate::PAIRS).unwrap();
    assert!(losses[0].starts_with("3 extra shortcuts"));
    let kept: String = db
        .query_row(
            "SELECT group_concat(id) FROM (SELECT id FROM bookmarks ORDER BY id)",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, "c2,f1");
}

const NOTES: Pair = Pair {
    up: "CREATE TABLE notes (note TEXT);",
    down: "DROP TABLE notes;",
    losses: Some(|db| {
        let count: i64 = db
            .query_row("SELECT count(*) FROM notes", [], |r| r.get(0))
            .unwrap();
        Ok((count > 0).then(|| format!("{count} notes will be removed.")))
    }),
};
const COLOR: Pair = Pair {
    up: "CREATE TABLE color (id TEXT);",
    down: "DROP TABLE color;",
    losses: None,
};
const YES: Prompts = Prompts {
    fallback: |_| panic!("unexpected failure"),
    downgrade: |message| {
        assert!(message.contains("1 notes"));
        true
    },
};

fn future(profile: &Profile, loss: bool) {
    let db = profile.open();
    let conn = db.conn.lock().unwrap();
    migrate::apply(&conn, &future_steps(&[NOTES, COLOR])).unwrap();
    migrate::apply(&conn, &future_steps(&[NOTES, COLOR])).unwrap();
    assert_eq!(migrate::target(&conn).unwrap(), Some(migrate::CURRENT));
    conn.execute("INSERT INTO tags VALUES ('/latest','blue',99)", [])
        .unwrap();
    if loss {
        conn.execute("INSERT INTO notes VALUES ('new')", [])
            .unwrap();
    }
    rollback::prepare(&conn, &profile.0, &future_steps(&[NOTES, COLOR])).unwrap();
    assert_eq!(migrate::version(&conn).unwrap(), migrate::CURRENT + 2);
}

#[test]
fn new_install_has_no_copy_or_backup() {
    let p = Profile::new();
    let db = p.open();
    db.prepare_rollback().unwrap();
    assert!(!p.dir().join("rollback.db").exists());
    assert!(backups::list(&p.0).0.is_empty());
    assert_eq!(db.backup_settings().unwrap().keep, 3);
}

#[test]
fn skipped_versions_preserve_recent_changes_and_original_target() {
    let p = Profile::new();
    future(&p, false);
    let db = p.open();
    assert_eq!(db.tags().get("/latest").unwrap(), "blue");
    assert_eq!(migrate::target(&db.conn.lock().unwrap()).unwrap(), None);
    let copies = backups::list(&p.0).0;
    assert_eq!(copies.len(), 1);
    assert_eq!(copies[0].version, migrate::CURRENT + 2);
    assert!(!p.dir().join("rollback.json").exists());
}

#[test]
fn cancelling_a_lossy_rollback_preserves_the_source_and_can_be_retried() {
    let p = Profile::new();
    future(&p, true);
    let hash = files::digest(&p.0).unwrap();
    assert!(before_open(&p.0, &SILENT).is_err());
    assert_eq!(files::digest(&p.0).unwrap(), hash);
    assert!(before_open(&p.0, &YES).unwrap().is_some());
    assert_eq!(migrate::version(&p.raw()).unwrap(), migrate::CURRENT);
}

#[test]
fn changed_source_or_candidate_invalidates_rollback() {
    for candidate in [true, false] {
        let p = Profile::new();
        future(&p, false);
        let file = if candidate {
            p.dir().join("rollback.db")
        } else {
            p.0.clone()
        };
        Connection::open(file)
            .unwrap()
            .execute("DELETE FROM tags", [])
            .unwrap();
        assert!(before_open(&p.0, &YES).is_err());
        assert_eq!(migrate::version(&p.raw()).unwrap(), migrate::CURRENT + 2);
    }
}

#[test]
fn an_unfinished_session_never_reuses_the_last_copy() {
    let p = Profile::new();
    future(&p, false);
    rollback::invalidate(&p.0).unwrap();
    assert!(before_open(&p.0, &YES).is_err());
    assert_eq!(migrate::version(&p.raw()).unwrap(), migrate::CURRENT + 2);
}

#[test]
fn failing_a_jump_rolls_back_all_steps_and_target() {
    let p = Profile::new();
    drop(p.open());
    let db = p.raw();
    let failed = Pair {
        up: "INSERT INTO missing VALUES(1)",
        ..COLOR
    };
    assert!(migrate::apply(&db, &future_steps(&[NOTES, failed])).is_err());
    assert_eq!(migrate::version(&db).unwrap(), migrate::CURRENT);
    assert_eq!(migrate::target(&db).unwrap(), None);
    assert!(!migrate::has_table(&db, "notes").unwrap());
    let bad = Pair {
        down: "DELETE FROM missing",
        ..NOTES
    };
    migrate::apply(&db, &future_steps(&[NOTES, COLOR])).unwrap();
    assert!(rollback::prepare(&db, &p.0, &future_steps(&[bad, COLOR])).is_err());
    assert!(!p.dir().join("rollback.json").exists());
    assert!(migrate::has_table(&db, "color").unwrap());
}

#[test]
fn advancing_again_targets_the_last_successful_upgrade() {
    let p = Profile::new();
    drop(p.open());
    let db = p.raw();
    migrate::apply(&db, &future_steps(&[NOTES])).unwrap();
    migrate::apply(&db, &future_steps(&[NOTES, COLOR])).unwrap();
    assert_eq!(migrate::target(&db).unwrap(), Some(migrate::CURRENT + 1));
    rollback::prepare(&db, &p.0, &future_steps(&[NOTES, COLOR])).unwrap();
    drop(db);
    assert!(
        before_open(&p.0, &YES).is_err(),
        "cannot use a copy newer than this build"
    );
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
fn restores_wal_data_without_replaying_jobs_or_secret_cleanup() {
    let p = Profile::new();
    let db = p.open();
    let conn = p.raw();
    conn.execute_batch("INSERT INTO journal (id,kind,operation,label,status,request,created_at,updated_at)
       VALUES ('1','job','copy','copy','running','{}',1,2),('2','job','move','move','cancelling','{}',1,2);
       INSERT INTO journal_items(job_id,position,source) VALUES ('1',0,'a'),('2',0,'b');
       INSERT INTO secret_cleanup VALUES ('expired',0);").unwrap();
    assert!(p.dir().join("phyle.db-wal").metadata().unwrap().len() > 0);
    let path = backups::before(&p.0, &conn, SILENT.fallback).unwrap();
    let backup = restore::inspect(path.clone()).unwrap();
    assert!(restore::install(&p.0, &backup).is_err(), "another owner");
    drop(conn);
    drop(db);
    fs::write(&p.0, b"damaged").unwrap();
    let old = restore::install(&p.0, &backup).unwrap();
    assert_eq!(fs::read(old.join("phyle.db")).unwrap(), b"damaged");
    let db = p.open();
    assert_eq!(db.journal_list(10).unwrap().entries.len(), 2);
    assert!(db.interrupted_jobs().unwrap().is_empty() && db.stranded_jobs().unwrap().is_empty());
    assert_eq!(
        p.raw()
            .query_row("SELECT count(*) FROM secret_cleanup", [], |r| r
                .get::<_, usize>(0))
            .unwrap(),
        0
    );
    assert_eq!(files::digest(&path).unwrap(), backup.hash);
}

#[test]
fn unversioned_settings_are_backed_up_and_restorable() {
    let p = Profile::new();
    p.raw()
        .execute_batch(
            "CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        INSERT INTO meta VALUES ('ui:settings', '{}');",
        )
        .unwrap();
    drop(p.open());
    let copy = backups::list(&p.0).0.pop().unwrap();
    assert_eq!(copy.version, 0);
    restore::install(&p.0, &copy).unwrap();
    assert_eq!(
        query::meta_get(&p.raw(), "ui:settings").unwrap().as_deref(),
        Some("{}")
    );
    assert_eq!(migrate::version(&p.raw()).unwrap(), migrate::CURRENT);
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
    assert_eq!(copy.version, 2);
    let kept = restore::install(&p.0, &copy).unwrap();
    assert!(kept.join("phyle.db").exists());
    assert_eq!(migrate::version(&p.raw()).unwrap(), migrate::CURRENT);
    fs::write(&copy.path, b"bad").unwrap();
    assert!(matches!(
        restore::install(&p.0, &copy),
        Err(Fault::Store(message)) if message.contains("checksum mismatch")
    ));
    // A concurrent test's child can inherit the lock until exec. Wait only
    // for that descriptor to close, never retry the restore itself.
    let deadline = Instant::now() + Duration::from_secs(2);
    while location::claim(&p.0).unwrap().is_none() {
        assert!(Instant::now() < deadline, "failed restore kept the lock");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn all_supported_targets_match_the_schema_that_will_open_them() {
    for target in migrate::BASE..=migrate::CURRENT {
        let copy = Connection::open_in_memory().unwrap();
        migrate::create(&copy).unwrap();
        if target != migrate::CURRENT {
            migrate::reverse(&copy, target, migrate::PAIRS).unwrap();
        }
        check_schema(&copy, target).unwrap();
        migrate::upgrade(&copy).unwrap();
        check_schema(&copy, migrate::CURRENT).unwrap();
    }
}

#[test]
fn interrupted_restore_blocks_startup_until_explicit_recovery() {
    let p = Profile::new();
    drop(p.open());
    let backup = backups::before(&p.0, &p.raw(), SILENT.fallback).unwrap();
    fs::write(p.dir().join("restore.pending"), b"interrupted").unwrap();
    assert!(Db::open_scratch(p.0.clone()).is_err());
    restore::install(&p.0, &restore::inspect(backup).unwrap()).unwrap();
    drop(p.open());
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
