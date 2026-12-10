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

use rusqlite::Connection;

use super::{count_rows, fresh, job, open, raw, user_version, MemoryKeyring, Scratch};
use crate::db::schema::UPGRADES;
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
    store
        .put_journal_entry(job("journal-job", "completed"))
        .expect("journal entry should save");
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
fn a_new_file_is_brought_to_version_one() {
    let scratch = Scratch::new("migrate-fresh");
    let store = fresh(&scratch);

    assert_eq!(UPGRADES.len(), 1);
    assert_eq!(user_version(&store), 1);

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
            "meta",
            "recents",
            "secret_cleanup",
            "tags",
        ]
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
    assert_eq!(user_version(&reopened), 1);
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
            .pragma_update(None, "user_version", 2_i64)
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
    assert_eq!(version, 2);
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
    assert_eq!(user_version(&reopened), 1);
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

    assert_eq!(user_version(&store), 1);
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
