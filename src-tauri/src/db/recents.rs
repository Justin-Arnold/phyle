//! Recently visited folders, newest first, at most fifty. Visits are stamped
//! in milliseconds, since they come in quick succession.

use rusqlite::{params, Row};
use serde::Serialize;

use super::query::{Context, Record};
use super::{now_millis, Db};
use crate::error::Result;

/// How many recent folders are kept.
pub(super) const KEPT: i64 = 50;

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Recent {
    pub path: String,
    pub name: String,
    pub visited_at: i64,
}

impl Record for Recent {
    const TABLE: &'static str = "recents";
    const COLUMNS: &'static str = "path, name, visited_at";

    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            path: row.get(0)?,
            name: row.get(1)?,
            visited_at: row.get(2)?,
        })
    }
}

impl Db {
    pub fn recents(&self) -> Result<Vec<Recent>> {
        self.run(|conn| {
            Recent::select_all(conn, "ORDER BY visited_at DESC LIMIT ?1", [KEPT])
                .ctx("Unable to read recent locations")
        })
    }

    /// Records a visit to `path` under `name` as given. A blank
    /// path is ignored. Only the newest fifty are kept.
    pub fn push_recent(&self, path: String, name: String) -> Result<()> {
        let path = crate::paths::input(&path);
        if path.is_empty() {
            return Ok(());
        }

        self.run(|conn| {
            conn.execute(
                "INSERT INTO recents (path, name, visited_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(path) DO UPDATE SET name = excluded.name, visited_at = excluded.visited_at",
                params![path, name, now_millis()],
            )
            .ctx("Unable to record recent location")?;
            conn.execute(
                "DELETE FROM recents WHERE path NOT IN
                 (SELECT path FROM recents ORDER BY visited_at DESC LIMIT ?1)",
                [KEPT],
            )
            .ctx("Unable to trim recent locations")?;
            Ok(())
        })
    }

    /// Forgets `path`, matched exactly as given.
    pub fn remove_recent(&self, path: String) -> Result<()> {
        self.run(|conn| {
            conn.execute("DELETE FROM recents WHERE path = ?1", [path])
                .ctx("Unable to remove recent location")?;
            Ok(())
        })
    }

    pub fn clear_recents(&self) -> Result<()> {
        self.run(|conn| {
            conn.execute("DELETE FROM recents", [])
                .ctx("Unable to clear recent locations")?;
            Ok(())
        })
    }
}
