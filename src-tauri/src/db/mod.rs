//! Phyle's own database: one SQLite file holding bookmarks, tags, recent
//! folders, the job journal, settings, open-with defaults and saved remotes.

mod bookmarks;
mod credentials;
mod default_apps;
mod journal;
mod location;
mod prefs;
mod query;
mod recents;
mod remotes;
mod schema;
mod secrets;
mod tags;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use crate::error::{Error, ErrorKind, Result};
use credentials::{SecretStore, SystemKeyring};
use query::{Context, Sql};

pub use bookmarks::{Bookmark, BookmarkGroup, NewBookmark};
pub use default_apps::DefaultApp;
pub use journal::{JournalEntry, JournalUpdate};
pub use prefs::{PrefKey, WindowSize};
pub use recents::Recent;
pub use tags::TagShift;

/// The open database. Commands share one connection behind a lock. Tag
/// colors are also kept in memory, so stamping a folder listing never waits
/// on SQLite. A clone is another handle on the same database.
#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Connection>>,
    path: PathBuf,
    keyring: Arc<dyn SecretStore>,
    tags: Arc<Mutex<HashMap<String, String>>>,
}

impl Db {
    /// Opens the database in Phyle's data folder, creating or upgrading it.
    pub fn open() -> Result<Self> {
        Self::open_at(location::store_file()?)
    }

    /// Opens the database file at `path`, with secrets in the system keyring.
    fn open_at(path: PathBuf) -> Result<Self> {
        Self::open_with(path, Arc::new(SystemKeyring))
    }

    /// Opens the database file at `path`, keeping secrets in `keyring`.
    ///
    /// Opening brings the schema up to date, marks jobs a restart cut short as
    /// interrupted, adds the starter bookmarks once, and retries any keyring
    /// cleanup an earlier session left queued.
    fn open_with(path: PathBuf, keyring: Arc<dyn SecretStore>) -> Result<Self> {
        Self::set_aside_earlier(&path)?;
        location::prepare(&path)?;
        let conn = Connection::open(&path)
            .ctx("Unable to open app store")
            .map_err(|fault| fault.at(&path))?;
        location::lock_down(&path)?;
        let tags = Self::ready(&conn).map_err(|fault| fault.at(&path))?;

        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
            path,
            keyring,
            tags: Arc::new(Mutex::new(tags)),
        };
        db.sweep_secrets();
        Ok(db)
    }

    /// Keeps a file from before Phyle's own schema as `phyle.db.old`, so a new
    /// file starts in its place. Its tables have other names, and their rows
    /// are not carried over.
    fn set_aside_earlier(path: &Path) -> Result<()> {
        if !path.is_file() {
            return Ok(());
        }

        let earlier = Connection::open(path)
            .ctx("Unable to open app store")
            .and_then(|conn| schema::predates_schema(&conn))
            .map_err(|fault| fault.at(path))?;
        if earlier {
            location::keep_aside(path)?;
        }
        Ok(())
    }

    /// Readies a freshly opened connection and returns the saved tags.
    fn ready(conn: &Connection) -> Sql<HashMap<String, String>> {
        conn.execute_batch("PRAGMA secure_delete = ON;")
            .ctx("Unable to enable secure app store deletion")?;
        schema::upgrade(conn)?;
        bookmarks::seed_group(conn)?;
        journal::reconcile(conn)?;
        bookmarks::seed_bookmarks(conn)?;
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
