//! The store file itself: its permissions, its schema version, and keeping
//! data already in it.

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OpenFlags};

use super::{
    count_rows, fresh, open, raw, reopen, status_of, user_version, write_job, MemoryKeyring,
    Scratch,
};
use crate::db::migrate::UPGRADES;
use crate::db::{Db, PrefKey};
use crate::error::ErrorKind;
use crate::remote::RemoteConfig;

fn mode(path: &std::path::Path) -> u32 {
    fs::metadata(path)
        .expect("read metadata")
        .permissions()
        .mode()
        & 0o777
}

#[test]
fn the_store_folder_and_file_are_made_private() {
    let scratch = Scratch::new("private-permissions");
    fs::create_dir_all(&scratch.folder).expect("create permissive test directory");
    fs::set_permissions(&scratch.folder, fs::Permissions::from_mode(0o755))
        .expect("set permissive test directory mode");
    fs::write(&scratch.file, []).expect("create permissive test store");
    fs::set_permissions(&scratch.file, fs::Permissions::from_mode(0o644))
        .expect("set permissive test store mode");

    let store = fresh(&scratch);
    let secure_delete: i64 = raw(&store)
        .query_row("PRAGMA secure_delete", [], |row| row.get(0))
        .expect("read secure delete setting");

    assert_eq!(secure_delete, 1);
    assert_eq!(mode(&scratch.folder), 0o700);
    assert_eq!(mode(&scratch.file), 0o600);
}

#[test]
fn opening_a_store_keeps_the_data_already_in_it() {
    let scratch = Scratch::new("existing-data");
    let keyring = Arc::new(MemoryKeyring::default());
    let settings = serde_json::json!({ "appearanceMode": "dark", "restoreSession": true });
    fs::create_dir_all(&scratch.folder).expect("create earlier store directory");
    let earlier = Connection::open(&scratch.file).expect("open earlier store");
    earlier
        .execute_batch("CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);")
        .expect("create earlier metadata table");
    earlier
        .execute(
            "INSERT INTO meta (key, value) VALUES (?1, ?2)",
            [
                "ui:settings",
                &serde_json::to_string(&settings).expect("serialize earlier settings"),
            ],
        )
        .expect("seed earlier settings");
    drop(earlier);

    let store = open(&scratch, keyring.clone());
    assert_eq!(
        store
            .pref(PrefKey::UiSettings)
            .expect("earlier settings should load"),
        Some(settings.clone())
    );
    store
        .push_recent("/tmp/existing".to_string(), "Existing".to_string())
        .expect("recent location should save");
    let remote = RemoteConfig {
        id: "existing_remote".to_string(),
        name: "Existing Remote".to_string(),
        scheme: "fs".to_string(),
        root: Some("/tmp/existing".to_string()),
        options: HashMap::from([("custom".to_string(), "preserved".to_string())]),
    };
    store
        .save_remote(remote.clone())
        .expect("remote should save");
    write_job(&store, "journal-job", "completed");
    drop(store);

    let reopened = open(&scratch, keyring);
    assert_eq!(
        reopened
            .pref(PrefKey::UiSettings)
            .expect("settings should reload"),
        Some(settings)
    );
    let recent = reopened.recents().expect("recent locations should reload");
    assert_eq!(recent.len(), 1);
    assert_eq!(recent[0].path, "/tmp/existing");
    let remotes = reopened.remote_configs().expect("remotes should reload");
    assert_eq!(remotes.len(), 1);
    assert_eq!(remotes[0].id, remote.id);
    assert_eq!(remotes[0].options, remote.options);
}

#[test]
fn a_new_file_is_brought_to_the_latest_version() {
    let scratch = Scratch::new("migrate-fresh");
    let store = fresh(&scratch);

    assert_eq!(UPGRADES.len(), 3);
    assert_eq!(user_version(&store), crate::db::migrate::CURRENT as i64);

    let mut tables = raw(&store)
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .expect("prepare table query")
        .query_map([], |row| row.get::<_, String>(0))
        .expect("query tables")
        .collect::<Result<Vec<_>, _>>()
        .expect("read tables");
    tables.sort();
    assert_eq!(
        tables,
        vec![
            "bookmark_groups",
            "bookmarks",
            "default_apps",
            "journal",
            "journal_items",
            "meta",
            "recents",
            "secret_cleanup",
            "tags",
        ]
    );
}

#[test]
fn version_two_favourites_keep_their_ids_groups_labels_and_order() {
    let scratch = Scratch::new("bookmarks-v2");
    fs::create_dir_all(&scratch.folder).unwrap();
    let backup = scratch.folder.join("stable.db");
    {
        let conn = Connection::open(&backup).unwrap();
        for sql in &UPGRADES[..2] {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(
            "PRAGMA user_version = 2;
          INSERT INTO meta VALUES ('bookmarks:seeded','1');
          INSERT INTO bookmark_groups VALUES ('work','Work',1,1,1);
          INSERT INTO bookmarks VALUES
          ('z','work','First','~/Documents','folder',NULL,0,1,1),
          ('a','work','Second','remote://nas/docs','folder',NULL,1,1,1);",
        )
        .unwrap();
    }
    fs::copy(&backup, &scratch.file).unwrap();
    for _ in 0..2 {
        let store = reopen(&scratch);
        assert_eq!(user_version(&store), crate::db::migrate::CURRENT as i64);
        let listed = store.bookmarks().unwrap();
        assert_eq!(listed.len(), 2);
        for (index, (id, name, path)) in [
            ("z", "First", "~/Documents"),
            ("a", "Second", "remote://nas/docs"),
        ]
        .into_iter()
        .enumerate()
        {
            let row = &listed[index];
            assert_eq!(
                (
                    &*row.id,
                    &*row.name,
                    &*row.path,
                    &*row.group_id,
                    row.position,
                    row.is_file
                ),
                (id, name, path, "work", index as i64, false)
            );
        }
    }
    let old = Connection::open(backup).unwrap();
    assert_eq!(
        old.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    assert_eq!(
        old.query_row("SELECT COUNT(*) FROM bookmarks", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn a_failed_favourites_upgrade_keeps_the_old_version() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA user_version = 2; CREATE VIEW bookmarks AS SELECT 1 AS id;")
        .unwrap();
    assert!(crate::db::migrate::upgrade(&conn).is_err());
    assert_eq!(
        conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn reopening_never_runs_an_upgrade_twice() {
    let scratch = Scratch::new("migrate-reopen");

    {
        let store = fresh(&scratch);
        raw(&store)
            .execute_batch("DROP TABLE default_apps;")
            .expect("drop a migrated table");
    }

    let reopened = fresh(&scratch);
    assert_eq!(user_version(&reopened), crate::db::migrate::CURRENT as i64);
    let error = reopened
        .default_app("ext:txt")
        .expect_err("the dropped table should stay dropped");
    assert_eq!(error.kind, ErrorKind::Db);
}

#[test]
fn a_file_from_a_newer_phyle_is_refused_untouched() {
    let scratch = Scratch::new("migrate-newer");

    {
        let store = fresh(&scratch);
        raw(&store)
            .pragma_update(None, "user_version", crate::db::migrate::CURRENT as i64 + 1)
            .expect("bump user_version");
    }

    let error = match Db::open_with(scratch.file.clone(), Arc::new(MemoryKeyring::default())) {
        Ok(_) => panic!("a newer store should be refused"),
        Err(error) => error,
    };
    assert_eq!(error.kind, ErrorKind::Db);
    assert_eq!(
        error.message,
        "The app store was written by a newer version of Phyle."
    );
    assert_eq!(
        error.path.as_deref(),
        Some(scratch.file.to_string_lossy().as_ref())
    );

    let untouched = Connection::open(&scratch.file).expect("open raw store");
    let version: i64 = untouched
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("read user_version");
    assert_eq!(version, crate::db::migrate::CURRENT as i64 + 1);
}

#[test]
fn a_negative_version_counts_as_no_upgrades_applied() {
    let scratch = Scratch::new("migrate-negative");

    {
        let store = fresh(&scratch);
        store
            .save_pref(PrefKey::UiSettings, serde_json::json!({ "kept": true }))
            .expect("save settings");
        raw(&store)
            .pragma_update(None, "user_version", -1_i64)
            .expect("set negative user_version");
    }

    let reopened = fresh(&scratch);
    assert_eq!(user_version(&reopened), crate::db::migrate::CURRENT as i64);
    assert_eq!(
        reopened.pref(PrefKey::UiSettings).expect("read settings"),
        Some(serde_json::json!({ "kept": true }))
    );
}

/// Writes a file the way a build from before Phyle's own schema did: a
/// version of 1 and tables with other names.
fn write_earlier_file(path: &Path) {
    fs::create_dir_all(path.parent().expect("scratch folder")).expect("make scratch folder");
    let conn = Connection::open(path).expect("create earlier store");
    conn.execute_batch(
        "CREATE TABLE settings_kv (key TEXT PRIMARY KEY, value TEXT NOT NULL);
         INSERT INTO settings_kv VALUES ('theme', 'dark');
         PRAGMA user_version = 1;",
    )
    .expect("write earlier store");
}

fn has_table(path: &Path, table: &str) -> bool {
    Connection::open(path)
        .expect("open raw store")
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            [table],
            |row| row.get(0),
        )
        .expect("read tables")
}

#[test]
fn a_file_from_before_phyles_schema_is_kept_aside_and_a_new_one_started() {
    let scratch = Scratch::new("set-aside");
    write_earlier_file(&scratch.file);

    let store = fresh(&scratch);
    let kept = scratch.folder.join("phyle.db.old");

    assert_eq!(user_version(&store), crate::db::migrate::CURRENT as i64);
    assert_eq!(count_rows(&store, "bookmarks"), 4, "the starter bookmarks");
    assert!(
        has_table(&kept, "settings_kv"),
        "the earlier file is kept whole"
    );
    assert!(!has_table(&scratch.file, "settings_kv"));
    assert_eq!(mode(&scratch.file), 0o600);
}

#[test]
fn a_second_earlier_file_does_not_replace_the_first_kept_one() {
    let scratch = Scratch::new("set-aside-twice");
    write_earlier_file(&scratch.file);
    drop(fresh(&scratch));
    fs::remove_file(&scratch.file).expect("remove the new store");
    write_earlier_file(&scratch.file);

    drop(fresh(&scratch));

    assert!(scratch.folder.join("phyle.db.old").is_file());
    assert!(scratch.folder.join("phyle.db.old.2").is_file());
}

#[test]
fn phyles_own_file_is_never_set_aside() {
    let scratch = Scratch::new("set-aside-own");
    drop(fresh(&scratch));

    let reopened = fresh(&scratch);

    assert_eq!(count_rows(&reopened, "bookmarks"), 4);
    assert!(!scratch.folder.join("phyle.db.old").exists());
}

/// The commands' way in: asking returns at once even while another thread
/// holds the connection, as a commit waiting on a busy disk does, and the
/// work runs once the connection is free.
#[test]
fn work_in_the_background_never_holds_up_the_thread_asking() {
    let scratch = Scratch::new("in-background");
    let store = fresh(&scratch);
    let (held, holding) = mpsc::channel();
    let (release, released) = mpsc::channel::<()>();
    let holder = {
        let store = store.clone();
        thread::spawn(move || {
            let _connection = raw(&store);
            held.send(()).expect("say the store is held");
            // Asking on this thread's terms would wait out the whole 10 s.
            let _ = released.recv_timeout(Duration::from_secs(10));
        })
    };
    holding.recv().expect("wait for the store to be held");

    let asked = Instant::now();
    let done = Arc::new(AtomicBool::new(false));
    let pushed = store.in_background({
        let done = done.clone();
        move |db| {
            let pushed = db.push_recent("/srv/one".into(), "one".into());
            done.store(true, Ordering::SeqCst);
            pushed
        }
    });
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "asking waited for the store"
    );
    assert!(
        !done.load(Ordering::SeqCst),
        "the work ran around the held store"
    );

    release.send(()).expect("release the store");
    holder.join().expect("the holder finishes");
    tauri::async_runtime::block_on(pushed).expect("the work runs once the store is free");
    let paths: Vec<String> = store
        .recents()
        .expect("list recents")
        .into_iter()
        .map(|recent| recent.path)
        .collect();
    assert_eq!(paths, ["/srv/one"]);
}

/// `<store>-wal` or `<store>-shm`.
fn sidecar(scratch: &Scratch, suffix: &str) -> std::path::PathBuf {
    scratch.folder.join(format!("phyle.db{suffix}"))
}

fn recent_paths(store: &Db) -> Vec<String> {
    store
        .recents()
        .expect("list recents")
        .into_iter()
        .map(|recent| recent.path)
        .collect()
}

/// Opens the file the way a look at someone's real store must: read only.
fn read_only(scratch: &Scratch) -> Connection {
    let uri = format!("file:{}?mode=ro", scratch.file.display());
    Connection::open_with_flags(
        uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .expect("open the store read only")
}

fn read_only_recents(scratch: &Scratch) -> Vec<String> {
    read_only(scratch)
        .prepare("SELECT path FROM recents ORDER BY path")
        .expect("prepare recents")
        .query_map([], |row| row.get(0))
        .expect("query recents")
        .collect::<Result<_, _>>()
        .expect("read recents")
}

#[test]
fn commits_go_to_a_write_ahead_log_synced_at_checkpoints() {
    let scratch = Scratch::new("wal-mode");
    let store = fresh(&scratch);
    let conn = raw(&store);

    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .expect("read journal mode");
    let synchronous: i64 = conn
        .query_row("PRAGMA synchronous", [], |row| row.get(0))
        .expect("read synchronous");
    let autocheckpoint: i64 = conn
        .query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))
        .expect("read autocheckpoint");

    assert_eq!(mode, "wal");
    assert_eq!(synchronous, 1, "NORMAL");
    assert_eq!(autocheckpoint, 0, "checkpoints only when asked");
}

#[test]
fn another_connection_sees_commits_while_the_store_is_open() {
    let scratch = Scratch::new("wal-second-reader");
    let store = fresh(&scratch);
    store
        .push_recent("/srv/seen".into(), "seen".into())
        .expect("push a recent");

    assert!(sidecar(&scratch, "-wal").is_file());
    assert_eq!(read_only_recents(&scratch), ["/srv/seen"]);
}

#[test]
fn a_commit_survives_the_app_ending_without_closing_the_store() {
    let scratch = Scratch::new("wal-crash");
    let store = fresh(&scratch);
    store
        .push_recent("/srv/kept".into(), "kept".into())
        .expect("push a recent");
    // As a crash or an exit that skips destructors leaves it: the log is
    // never written into the file.
    std::mem::forget(store);
    assert!(fs::metadata(sidecar(&scratch, "-wal")).expect("log").len() > 0);

    let reopened = fresh(&scratch);

    assert_eq!(recent_paths(&reopened), ["/srv/kept"]);
}

#[test]
fn a_checkpoint_writes_the_log_into_the_file_and_empties_it() {
    let scratch = Scratch::new("wal-checkpoint");
    let store = fresh(&scratch);
    store
        .push_recent("/srv/written".into(), "written".into())
        .expect("push a recent");
    assert!(fs::metadata(sidecar(&scratch, "-wal")).expect("log").len() > 0);

    store.checkpoint().expect("checkpoint");

    assert_eq!(
        fs::metadata(sidecar(&scratch, "-wal")).expect("log").len(),
        0
    );
    std::mem::forget(store);
    let copy = scratch.folder.join("copy.db");
    fs::copy(&scratch.file, &copy).expect("copy the file alone");
    let alone = Connection::open(&copy).expect("open the copy");
    let paths: Vec<String> = alone
        .prepare("SELECT path FROM recents")
        .expect("prepare recents")
        .query_map([], |row| row.get(0))
        .expect("query recents")
        .collect::<Result<_, _>>()
        .expect("read recents");
    assert_eq!(
        paths,
        ["/srv/written"],
        "the file holds the commit by itself"
    );
}

#[test]
fn a_closed_store_still_opens_read_only() {
    let scratch = Scratch::new("wal-read-only-closed");
    let store = fresh(&scratch);
    store
        .push_recent("/srv/closed".into(), "closed".into())
        .expect("push a recent");
    drop(store);

    assert_eq!(read_only_recents(&scratch), ["/srv/closed"]);
}

#[test]
fn the_log_and_its_index_are_private() {
    let scratch = Scratch::new("wal-private");
    let store = fresh(&scratch);
    store
        .push_recent("/srv/private".into(), "private".into())
        .expect("push a recent");

    assert_eq!(mode(&sidecar(&scratch, "-wal")), 0o600);
    assert_eq!(mode(&sidecar(&scratch, "-shm")), 0o600);
}

#[test]
fn a_file_set_aside_keeps_the_commits_still_in_its_log() {
    let scratch = Scratch::new("set-aside-log");
    write_earlier_file(&scratch.file);
    let earlier = Connection::open(&scratch.file).expect("reopen the earlier store");
    earlier
        .execute_batch(
            "PRAGMA journal_mode = WAL;
             INSERT INTO settings_kv VALUES ('font', 'mono');",
        )
        .expect("commit to the earlier store's log");
    // Still open, as a crash leaves it: the commit is only in the log.
    std::mem::forget(earlier);
    assert!(sidecar(&scratch, "-wal").is_file());

    let store = fresh(&scratch);

    let kept = Connection::open(scratch.folder.join("phyle.db.old")).expect("open the kept file");
    let font: String = kept
        .query_row(
            "SELECT value FROM settings_kv WHERE key = 'font'",
            [],
            |row| row.get(0),
        )
        .expect("the kept file has its last commit");
    assert_eq!(font, "mono");
    assert_eq!(
        count_rows(&store, "bookmarks"),
        4,
        "the new file started clean"
    );
}

#[test]
fn only_the_phyle_owning_the_store_reconciles_its_journal() {
    let scratch = Scratch::new("owner");
    let first = fresh(&scratch);
    write_job(&first, "copy-live", "running");

    let second = fresh(&scratch);

    assert!(first.owns_store());
    assert!(!second.owns_store());
    let status = |store: &Db| status_of(store, "copy-live").expect("the job");
    assert_eq!(status(&second), "running", "the owner's job is left alone");

    drop(first);
    drop(second);
    let third = reopen(&scratch);

    assert!(third.owns_store(), "the lock goes with the last owner");
    assert_eq!(status(&third), "interrupted");
}
