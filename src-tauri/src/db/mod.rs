//! Phyle's own database: one SQLite file holding bookmarks, tags, recent
//! folders, the job journal, settings, open-with defaults and saved remotes.

mod bookmarks;
mod credentials;
mod default_apps;
mod journal;
mod location;
mod migrate;
mod prefs;
mod query;
mod recents;
pub(crate) mod recovery;
mod remotes;
pub use recovery::BackupSettings;
mod secrets;
mod tags;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs::File;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::error::{Error, ErrorKind, Result};
use credentials::{SecretStore, SystemKeyring};
use query::{Context, Sql};

pub use bookmarks::{Bookmark, BookmarkGroup, FavoriteChange, NewBookmark};
pub use default_apps::DefaultApp;
pub use journal::{
    Batch, ItemPhase, ItemRow, JobFollowUp, JobRow, JournalEntry, JournalKind, JournalPage,
    JournalWriter, LogLine, StoredItem, StoredJob,
};
pub use prefs::{PrefKey, WindowSize};
pub use recents::Recent;
pub use remotes::RemoteDependents;
pub(crate) use secrets::is_secret_option;
pub use tags::TagShift;

/// The open database. Commands share one connection behind a lock. Tag
/// colors are also kept in memory, so stamping a folder listing never waits
/// on SQLite. A clone is another handle on the same database.
///
/// One Phyle at a time owns a store, holding its lock for as long as it
/// runs; another one opening it is told so by [`Db::owns_store`].
#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    path: PathBuf,
    keyring: Arc<dyn SecretStore>,
    tags: Arc<Mutex<HashMap<String, String>>>,
    owner: Option<Arc<File>>,
}

pub(crate) enum Startup {
    Owner(Db),
    Handoff(PathBuf),
}

impl Db {
    /// A second desktop instance hands off without opening SQLite.
    pub(crate) fn start() -> Result<Startup> {
        let path = location::store_file()?;
        let Some(owner) = location::claim(&path)? else {
            return Ok(Startup::Handoff(location::handoff_socket(&path)));
        };
        Self::claimed(
            path,
            Arc::new(SystemKeyring),
            Some(Arc::new(owner)),
            &recovery::DESKTOP,
        )
        .map(Startup::Owner)
    }

    #[cfg(test)]
    /// Opens the database file at `path`, with secrets in the system keyring.
    fn open_at(path: PathBuf) -> Result<Self> {
        Self::open_with(path, Arc::new(SystemKeyring))
    }

    #[cfg(test)]
    fn open_with(path: PathBuf, keyring: Arc<dyn SecretStore>) -> Result<Self> {
        let owner = location::claim(&path)?.map(Arc::new);
        Self::claimed(path, keyring, owner, &recovery::SILENT)
    }

    fn claimed(
        path: PathBuf,
        keyring: Arc<dyn SecretStore>,
        owner: Option<Arc<File>>,
        ask: &recovery::Prompts,
    ) -> Result<Self> {
        let mut backup = None;
        if owner.is_some() {
            backup = recovery::before_open(&path, ask).map_err(|f| f.at(&path))?;
            location::prepare(&path)?;
        }
        let conn = Connection::open(&path)
            .ctx("Unable to open app store")
            .map_err(|fault| fault.at(&path))?;
        let tags = if owner.is_some() {
            let tags = Self::ready(&conn).map_err(|fault| fault.at(&path))?;
            location::lock_down(&path)?;
            if backup.is_some() {
                let check = recovery::reopen(&path);
                check.map_err(|f| f.at(&path))?;
            }
            recovery::after_open(&path, backup.as_deref());
            tags
        } else {
            tags::load(&conn).map_err(|f| f.at(&path))?
        };

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            path,
            keyring,
            tags: Arc::new(Mutex::new(tags)),
            owner,
        };
        if db.owns_store() {
            db.sweep_secrets();
        }
        Ok(db)
    }

    /// Opens a store at `path` for tests outside the database's own, with
    /// a keyring that holds nothing.
    #[cfg(test)]
    pub(crate) fn open_scratch(path: PathBuf) -> Result<Self> {
        Self::open_with(path, Arc::new(credentials::NoKeyring))
    }

    /// Opens a store at `path` for tests outside the database's own, with
    /// a keyring kept in memory.
    #[cfg(test)]
    pub(crate) fn open_scratch_with_secrets(path: PathBuf) -> Result<Self> {
        Self::open_with(path, Arc::new(tests::MemoryKeyring::default()))
    }

    /// Whether this Phyle owns the store. Another Phyle already running on
    /// the same data folder does otherwise.
    pub fn owns_store(&self) -> bool {
        self.owner.is_some()
    }

    /// Where Phyle writes what went wrong that it can't show.
    pub fn log_file(&self) -> PathBuf {
        location::log_file(&self.path)
    }

    /// Where the Phyle that owns the store listens for another one starting.
    pub fn handoff_socket(&self) -> PathBuf {
        location::handoff_socket(&self.path)
    }

    /// Readies a freshly opened connection and returns the saved tags. The
    /// store's `owner` reconciles the journal.
    fn ready(conn: &Connection) -> Sql<HashMap<String, String>> {
        configure(conn)?;
        // Checkpoints run when Phyle asks for them, off the main connection,
        // so a command never waits on one.
        conn.pragma_update(None, "wal_autocheckpoint", 0)
            .ctx("Unable to configure the app store")?;
        if migrate::fresh(conn)? {
            migrate::create(conn)?;
        } else {
            migrate::upgrade(conn)?;
        }
        bookmarks::seed_group(conn)?;
        journal::reconcile(conn)?;
        bookmarks::seed_bookmarks(conn)?;
        tags::drop_blank(conn)?;
        tags::load(conn)
    }

    /// Starts `work` on the blocking thread pool at once and returns its
    /// result when done. The commands go through this: every commit waits
    /// for the disk to confirm it, which takes seconds while the disk is
    /// busy writing out a big copy, and a command run on the main thread
    /// would hold up every other command and event until then.
    pub fn in_background<T, F>(&self, work: F) -> impl Future<Output = Result<T>> + Send + 'static
    where
        T: Send + 'static,
        F: FnOnce(&Db) -> Result<T> + Send + 'static,
    {
        let db = self.clone();
        let task = tauri::async_runtime::spawn_blocking(move || work(&db));
        async move {
            task.await.map_err(|error| {
                Error::new(
                    ErrorKind::TaskJoin,
                    format!("Database task failed: {error}"),
                )
            })?
        }
    }

    /// Writes every commit kept in the write-ahead log into the file and
    /// empties the log, so nothing is left in it when Phyle exits.
    pub fn checkpoint(&self) -> Result<()> {
        self.run(checkpoint_truncate)
    }

    /// Runs `work` on the locked connection. A failure of the store itself is
    /// reported at the store file.
    fn run<T>(&self, work: impl FnOnce(&Connection) -> Sql<T>) -> Result<T> {
        self.conn
            .lock()
            .ctx("Unable to lock app store")
            .and_then(|conn| work(&conn))
            .map_err(|fault| fault.at(&self.path))
    }
}

/// Sets what every connection to the file needs: commits go to a
/// write-ahead log, which needs one sync per checkpoint rather than one per
/// commit; deleted rows are overwritten; and foreign keys are enforced.
///
/// A file on a filesystem without shared memory can't use the log, and
/// stays in its rollback journal.
fn configure(conn: &Connection) -> Sql<()> {
    let mode: String = conn
        .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
        .ctx("Unable to configure the app store")?;
    if !mode.eq_ignore_ascii_case("wal") {
        eprintln!(
            "phyle: the app store stays in {mode} mode; its filesystem has no write-ahead log"
        );
    }
    conn.execute_batch(
        "PRAGMA synchronous = NORMAL;
         PRAGMA secure_delete = ON;
         PRAGMA foreign_keys = ON;",
    )
    .ctx("Unable to configure the app store")
}

/// Moves every commit in the write-ahead log into the file and truncates
/// the log to nothing.
fn checkpoint_truncate(conn: &Connection) -> Sql<()> {
    let busy: i64 = conn
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))
        .ctx("Unable to write the app store's log into it")?;
    if busy != 0 {
        return Err(query::Fault::Store(
            "The database still has pending writes.".into(),
        ));
    }
    Ok(())
}

/// How long it has been since the Unix epoch; zero if the clock is earlier.
fn since_epoch() -> Duration {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
}

/// The time in whole seconds, as most tables store it.
fn now_secs() -> i64 {
    since_epoch().as_secs() as i64
}

/// The time in milliseconds, for rows written in quick succession: recent
/// folders, journal entries and the keyring cleanup queue.
fn now_millis() -> i64 {
    since_epoch().as_millis() as i64
}
