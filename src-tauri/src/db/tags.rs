//! Color tags on paths. The `tags` table is mirrored in memory, so folder
//! listings are stamped without a query. Paths are matched exactly as given.

use std::collections::HashMap;
use std::sync::MutexGuard;

use rusqlite::{params, Connection, OptionalExtension};
use serde::Deserialize;

use super::query::{query_all, Context, Sql};
use super::{now_secs, Db};
use crate::error::{Error, ErrorKind, Result};
use crate::model::Entry;

/// A tag to carry from the path `from` to the path `to`, where its item now is.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TagShift {
    pub from: String,
    pub to: String,
}

const SAVE: &str = "INSERT INTO tags (path, color, updated_at) VALUES (?1, ?2, ?3)
     ON CONFLICT(path) DO UPDATE SET color = excluded.color, updated_at = excluded.updated_at";

const DELETE: &str = "DELETE FROM tags WHERE path = ?1";

/// Deletes tags saved with a blank color, as Phyle once did; a blank color
/// now clears the tag. Run when the database opens.
pub(super) fn drop_blank(conn: &Connection) -> Sql<()> {
    conn.execute("DELETE FROM tags WHERE trim(color) = ''", [])
        .ctx("Unable to tidy file tags")?;
    Ok(())
}

/// Every saved tag, path to color. Read once, when the database opens.
pub(super) fn load(conn: &Connection) -> Sql<HashMap<String, String>> {
    query_all(conn, "SELECT path, color FROM tags", [], |row| {
        Ok((row.get(0)?, row.get(1)?))
    })
    .ctx("Unable to read file tags")
}

/// A tag that moved: the path it was on, the path it's on now, its color.
pub(super) type Moved = (String, String, String);

/// Moves the row of each `from` that has one to its `to`, replacing any
/// `to` had, all at once, as for items that moved together: names swapped
/// between them keep their own tags. Returns the tags that moved; the
/// caller updates the colors in memory with [`move_cached`].
pub(super) fn move_rows(conn: &Connection, moves: &[(String, String)]) -> Sql<Vec<Moved>> {
    let mut moved = Vec::new();
    for (from, to) in moves {
        if from == to {
            continue;
        }
        let color: Option<String> = conn
            .query_row("SELECT color FROM tags WHERE path = ?1", [from], |row| {
                row.get(0)
            })
            .optional()
            .ctx("Unable to move file tag")?;
        if let Some(color) = color {
            moved.push((from.clone(), to.clone(), color));
        }
    }
    for (from, _, _) in &moved {
        conn.execute(DELETE, [from])
            .ctx("Unable to move file tag")?;
    }
    let now = now_secs();
    for (_, to, color) in &moved {
        conn.execute(SAVE, params![to, color, now])
            .ctx("Unable to move file tag")?;
    }
    Ok(moved)
}

/// [`move_rows`]'s moves, made in the colors kept in memory.
pub(super) fn move_cached(cache: &mut HashMap<String, String>, moved: &[Moved]) {
    for (from, _, _) in moved {
        cache.remove(from);
    }
    for (_, to, color) in moved {
        cache.insert(to.clone(), color.clone());
    }
}

impl Db {
    /// A copy of every tag, path to color.
    pub fn tags(&self) -> HashMap<String, String> {
        self.tags
            .lock()
            .map(|tags| tags.clone())
            .unwrap_or_default()
    }

    /// Stamps each listed entry that has a tag with its color. Entries
    /// without one keep whatever color they had.
    pub fn tag_entries(&self, entries: &mut [Entry]) {
        let Ok(tags) = self.tags.lock() else {
            return;
        };

        for entry in entries {
            if let Some(color) = tags.get(&entry.path) {
                entry.tag_color = Some(color.clone());
            }
        }
    }

    /// Tags `path` with `color`, or clears its tag when `color` is `None`
    /// or blank.
    pub fn set_tag(&self, path: String, color: Option<String>) -> Result<()> {
        let color = color.filter(|color| !color.trim().is_empty());
        self.run(|conn| match &color {
            Some(color) => conn
                .execute(SAVE, params![path, color, now_secs()])
                .ctx("Unable to save file tag"),
            None => conn
                .execute(DELETE, [&path])
                .ctx("Unable to clear file tag"),
        })?;

        let mut tags = self.tag_cache()?;
        match color {
            Some(color) => tags.insert(path, color),
            None => tags.remove(&path),
        };
        Ok(())
    }

    /// Moves the tag on `from` to `to`, replacing any tag `to` had. Tags on
    /// paths inside `from` stay where they are.
    pub fn move_tag(&self, from: &str, to: &str) -> Result<()> {
        if from == to {
            return Ok(());
        }

        let Some(color) = self.tag_cache()?.get(from).cloned() else {
            return Ok(());
        };

        self.run(|conn| {
            conn.execute(DELETE, [from])
                .ctx("Unable to move file tag")?;
            conn.execute(SAVE, params![to, color, now_secs()])
                .ctx("Unable to move file tag")
        })?;

        let mut tags = self.tag_cache()?;
        tags.remove(from);
        tags.insert(to.to_string(), color);
        Ok(())
    }

    fn tag_cache(&self) -> Result<MutexGuard<'_, HashMap<String, String>>> {
        self.tags.lock().map_err(|error| {
            Error::new(ErrorKind::Db, format!("Unable to lock file tags: {error}"))
        })
    }
}
