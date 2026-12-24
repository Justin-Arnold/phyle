//! Tests for the database, by table, and the fixtures they share: a scratch
//! store file, an in-memory keyring, and raw access to the connection.

mod bookmarks;
mod default_apps;
mod groups;
mod journal;
mod moves;
mod prefs;
mod recents;
mod remotes;
mod secret_cleanup;
mod store;
mod tags;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use super::credentials::SecretStore;
use super::query::meta_get;
use super::{Db, ItemRow, JobFollowUp, JobRow};
use crate::error::{Error, ErrorKind, Result};

/// A store file in its own temporary folder, removed when dropped.
struct Scratch {
    folder: PathBuf,
    file: PathBuf,
}

impl Scratch {
    fn new(name: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock should be after UNIX epoch")
            .as_nanos();
        let folder = std::env::temp_dir().join(format!("phyle-db-test-{name}-{unique}"));
        let file = folder.join("phyle.db");
        Self { folder, file }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// A keyring held in memory, which can be told to fail.
#[derive(Default)]
pub(super) struct MemoryKeyring {
    secrets: Mutex<HashMap<String, String>>,
    /// Puts that may still succeed before every put fails; `None` for no
    /// limit.
    puts_left: Mutex<Option<usize>>,
    gets_fail: Mutex<bool>,
    removes_fail: Mutex<bool>,
}

impl MemoryKeyring {
    fn fail_puts(&self, fail: bool) {
        *self.puts_left.lock().expect("lock put failure") = fail.then_some(0);
    }

    fn fail_puts_after(&self, successes: usize) {
        *self.puts_left.lock().expect("lock put failure") = Some(successes);
    }

    fn fail_gets(&self, fail: bool) {
        *self.gets_fail.lock().expect("lock get failure") = fail;
    }

    fn fail_removes(&self, fail: bool) {
        *self.removes_fail.lock().expect("lock remove failure") = fail;
    }

    fn secrets(&self) -> HashMap<String, String> {
        self.secrets.lock().expect("lock secrets").clone()
    }

    fn forget_all(&self) {
        self.secrets.lock().expect("lock secrets").clear();
    }
}

impl SecretStore for MemoryKeyring {
    fn put(&self, reference: &str, secret: &str) -> Result<()> {
        let mut puts_left = self.puts_left.lock().expect("lock put failure");
        if let Some(left) = puts_left.as_mut() {
            if *left == 0 {
                return Err(keyring_down());
            }
            *left -= 1;
        }
        drop(puts_left);

        self.secrets
            .lock()
            .expect("lock secrets")
            .insert(reference.to_string(), secret.to_string());
        Ok(())
    }

    fn get(&self, reference: &str) -> Result<Option<String>> {
        if *self.gets_fail.lock().expect("lock get failure") {
            return Err(keyring_down());
        }

        Ok(self
            .secrets
            .lock()
            .expect("lock secrets")
            .get(reference)
            .cloned())
    }

    fn remove(&self, reference: &str) -> Result<()> {
        if *self.removes_fail.lock().expect("lock remove failure") {
            return Err(keyring_down());
        }

        self.secrets.lock().expect("lock secrets").remove(reference);
        Ok(())
    }
}

fn keyring_down() -> Error {
    Error::new(ErrorKind::Keyring, "Test credential store is unavailable.")
}

fn open(scratch: &Scratch, keyring: Arc<MemoryKeyring>) -> Db {
    Db::open_with(scratch.file.clone(), keyring).expect("test store should open")
}

fn fresh(scratch: &Scratch) -> Db {
    open(scratch, Arc::new(MemoryKeyring::default()))
}

/// Opens the store at `scratch` again once the last one is gone, waiting up
/// to two seconds for its lock: a process another test forks holds a copy
/// of the lock's descriptor until it execs, so the lock can outlast a drop.
fn reopen(scratch: &Scratch) -> Db {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let store = fresh(scratch);
        if store.owns_store() || std::time::Instant::now() >= deadline {
            return store;
        }
        drop(store);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// The store's connection, for statements the tests run themselves.
fn raw(store: &Db) -> MutexGuard<'_, Connection> {
    store.conn.lock().expect("lock test store")
}

fn read_meta(store: &Db, key: &str) -> Option<String> {
    meta_get(&raw(store), key).expect("read raw metadata")
}

fn write_meta(store: &Db, key: &str, value: &str) {
    raw(store)
        .execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
            [key, value],
        )
        .expect("write raw metadata");
}

fn count_rows(store: &Db, table: &str) -> i64 {
    raw(store)
        .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })
        .expect("count rows")
}

fn user_version(store: &Db) -> i64 {
    raw(store)
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .expect("read user_version")
}

/// Whether the bytes of `value` appear anywhere in the store at `path`: the
/// file, or the write-ahead log beside it that holds its latest commits.
fn file_contains(path: &Path, value: &str) -> bool {
    let mut bytes = fs::read(path).expect("read raw test store file");
    let mut log = path.as_os_str().to_owned();
    log.push("-wal");
    if let Ok(logged) = fs::read(log) {
        bytes.extend(logged);
    }
    bytes
        .windows(value.len())
        .any(|window| window == value.as_bytes())
}

/// A copy job of two items, created at 100.
fn job(id: &str) -> JobRow {
    JobRow {
        id: id.to_string(),
        operation: "copy".to_string(),
        label: "Copy files".to_string(),
        detail: "To /tmp/destination".to_string(),
        request: Some(r#"{"v":1,"kind":"copy"}"#.to_string()),
        as_root: false,
        created_at: 100,
        items: ["one", "two"]
            .iter()
            .enumerate()
            .map(|(position, name)| ItemRow {
                position: position as u32,
                source: format!("/tmp/source/{name}"),
                target: Some(format!("/tmp/destination/{name}")),
                options: None,
            })
            .collect(),
    }
}

/// Writes job `id` and gives it `status` at 200, as the queue would.
fn write_job(store: &Db, id: &str, status: &str) {
    let mut writer = store.journal_writer().expect("open the journal writer");
    writer
        .write(|batch| {
            batch.insert_job(&job(id))?;
            if status != "queued" {
                batch.set_status(id, status, None, JobFollowUp::None, 200)?;
            }
            Ok(())
        })
        .expect("write the job");
}

/// Job `id`'s status, if it's in the journal.
fn status_of(store: &Db, id: &str) -> Option<String> {
    use rusqlite::OptionalExtension;
    raw(store)
        .query_row("SELECT status FROM journal WHERE id = ?1", [id], |row| {
            row.get(0)
        })
        .optional()
        .expect("read the status")
}
