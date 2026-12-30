//! Bookmarks: the files and folders pinned in the sidebar, each in a group and at a
//! position within it. Positions in a group always run 0, 1, 2, … after a
//! change.

mod batch;
mod groups;
mod seed;

use rusqlite::{params, Connection, OptionalExtension, Row};
use serde::{Deserialize, Serialize};

use super::query::{with_tx, Context, Record, Sql};
use super::{now_secs, Db};
use crate::error::{Error, ErrorKind, Result};
use crate::paths;

pub use batch::FavoriteChange;
pub use groups::BookmarkGroup;
#[cfg(test)]
pub(super) use seed::SEEDED;
pub(super) use seed::{seed_bookmarks, seed_group};

/// The group bookmarks fall back to. It cannot be removed, and the UI knows
/// its id.
const DEFAULT_GROUP: &str = "favorites";
const DEFAULT_ICON: &str = "folder";

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: String,
    pub group_id: String,
    pub name: String,
    pub path: String,
    pub is_file: bool,
    pub icon: String,
    pub color: Option<String>,
    #[serde(rename = "sortOrder")]
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

/// A bookmark to add. Blank or missing values get defaults.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NewBookmark {
    pub group_id: Option<String>,
    pub name: Option<String>,
    pub path: String,
    pub icon: Option<String>,
    pub color: Option<String>,
    #[serde(rename = "sortOrder")]
    pub position: Option<i64>,
}

impl Record for Bookmark {
    const TABLE: &'static str = "bookmarks";
    const COLUMNS: &'static str =
        "id, group_id, name, path, icon, color, position, created_at, updated_at, is_file";

    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            group_id: row.get(1)?,
            name: row.get(2)?,
            path: row.get(3)?,
            icon: row.get(4)?,
            color: row.get(5)?,
            position: row.get(6)?,
            created_at: row.get(7)?,
            updated_at: row.get(8)?,
            is_file: row.get(9)?,
        })
    }
}

impl Bookmark {
    /// Every bookmark, in the order of their groups, then by position, then
    /// name.
    fn all(conn: &Connection) -> Sql<Vec<Self>> {
        Self::select_all(
            conn,
            "ORDER BY (SELECT position FROM bookmark_groups WHERE id = bookmarks.group_id) ASC, \
             group_id ASC, position ASC, name COLLATE NOCASE ASC",
            [],
        )
        .ctx("Unable to read favorites")
    }

    /// One group's bookmarks, by position, then name.
    pub(super) fn in_group(conn: &Connection, group_id: &str) -> Sql<Vec<Self>> {
        Self::select_all(
            conn,
            "WHERE group_id = ?1 ORDER BY position ASC, name COLLATE NOCASE ASC",
            [group_id],
        )
        .ctx("Unable to read favorites")
    }

    fn with_id(conn: &Connection, id: &str) -> Sql<Option<Self>> {
        Self::select_one(conn, "WHERE id = ?1", [id]).ctx("Unable to read favorite")
    }

    /// The position just past the last one in the group.
    fn next_position(conn: &Connection, group_id: &str) -> Sql<i64> {
        conn.query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM bookmarks WHERE group_id = ?1",
            [group_id],
            |row| row.get(0),
        )
        .ctx("Unable to read favorite order")
    }

    /// Writes the bookmark as a new row; `verb` is `INSERT` or
    /// `INSERT OR IGNORE`.
    fn insert(&self, conn: &Connection, verb: &str) -> rusqlite::Result<usize> {
        Self::insert_row(
            conn,
            verb,
            params![
                self.id,
                self.group_id,
                self.name,
                self.path,
                self.icon,
                self.color,
                self.position,
                self.created_at,
                self.updated_at,
                self.is_file
            ],
        )
    }
}

impl Db {
    pub fn bookmarks(&self) -> Result<Vec<Bookmark>> {
        self.run(Bookmark::all)
    }

    /// Adds a bookmark, or returns the one already saved for its path
    /// unchanged. An unknown group falls back to the default one; without a
    /// position the bookmark goes last.
    pub fn add_bookmark(&self, new: NewBookmark) -> Result<Bookmark> {
        self.run(|conn| {
            let mut path = clean_path(&new.path)?;
            let home = paths::home()?;
            let now = now_secs();

            let group_id = BookmarkGroup::known(conn, new.group_id.as_deref())?
                .unwrap_or_else(|| DEFAULT_GROUP.to_string());
            let key = batch::key(&path, &home);
            for saved in Bookmark::all(conn)? {
                if batch::key(&saved.path, &home) == key {
                    if saved.group_id == group_id {
                        return Ok(saved);
                    }
                    path = saved.path;
                }
            }
            let last = Bookmark::next_position(conn, &group_id)?;

            let bookmark = Bookmark {
                id: fresh_id::<Bookmark>(conn, "bookmark")?,
                group_id,
                name: filled(new.name).unwrap_or_else(|| name_for(&path)),
                is_file: false,
                icon: filled(new.icon).unwrap_or_else(|| DEFAULT_ICON.to_string()),
                color: filled(new.color),
                path,
                position: new.position.unwrap_or(last),
                created_at: now,
                updated_at: now,
            };
            bookmark
                .insert(conn, "INSERT")
                .ctx("Unable to add favorite")?;
            renumber(conn, &bookmark.group_id)?;

            Bookmark::with_id(conn, &bookmark.id)?.ok_or_else(|| {
                Error::new(ErrorKind::Db, "Favorite was not created.")
                    .at(bookmark.path)
                    .into()
            })
        })
    }

    /// A label belongs to one shortcut, even when other groups save the same path.
    pub fn rename_bookmark(&self, id: String, name: String) -> Result<Bookmark> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Enter a shortcut name.",
            ));
        }
        self.run(|conn| {
            conn.query_row(
                &format!(
                    "UPDATE bookmarks SET name = ?1, updated_at = ?2 WHERE id = ?3 RETURNING {}",
                    Bookmark::COLUMNS
                ),
                params![name, now_secs(), id],
                Bookmark::from_row,
            )
            .optional()
            .ctx("Unable to rename shortcut")?
            .ok_or_else(|| Error::new(ErrorKind::Missing, "The shortcut no longer exists.").into())
        })
    }

    /// Removes a bookmark and closes the gap it leaves in its group.
    pub fn remove_bookmark(&self, id: String) -> Result<()> {
        self.run(|conn| {
            let group_id = Bookmark::with_id(conn, &id)?
                .map_or_else(|| DEFAULT_GROUP.to_string(), |bookmark| bookmark.group_id);
            conn.execute("DELETE FROM bookmarks WHERE id = ?1", [&id])
                .ctx("Unable to remove favorite")?;
            renumber(conn, &group_id)
        })
    }

    /// Moves a bookmark to `index` in `target_group` (its own group when that
    /// is missing or unknown), and returns every bookmark. `index` is where
    /// it ends up among the group's other bookmarks, as the sidebar counts
    /// it. An unknown bookmark changes nothing.
    pub fn move_bookmark(
        &self,
        id: String,
        target_group: Option<String>,
        index: i64,
    ) -> Result<Vec<Bookmark>> {
        self.run(|conn| {
            if let Some(moving) = Bookmark::with_id(conn, &id)? {
                let target = BookmarkGroup::known(conn, target_group.as_deref())?
                    .unwrap_or_else(|| moving.group_id.clone());
                with_tx(conn, "Unable to move shortcut", |tx| {
                    relocate(tx, moving, &target, index, false)
                })?;
            }

            Bookmark::all(conn)
        })
    }
}

/// Place one shortcut in the target group. The caller owns the transaction.
fn relocate(
    conn: &Connection,
    mut moving: Bookmark,
    target: &str,
    index: i64,
    copy: bool,
) -> Sql<()> {
    if BookmarkGroup::known(conn, Some(target))?.is_none() {
        return Err(Error::new(ErrorKind::Missing, "The group no longer exists.").into());
    }
    let mut arrived = Bookmark::in_group(conn, target)?;
    let now = now_secs();
    if moving.group_id == target && !copy {
        arrived.retain(|row| row.id != moving.id);
    } else {
        let home = paths::home()?;
        let path = batch::key(&moving.path, &home);
        if arrived
            .iter()
            .any(|row| batch::key(&row.path, &home) == path)
        {
            return Ok(());
        }
        if copy {
            moving.id = fresh_id::<Bookmark>(conn, "bookmark")?;
            moving.group_id = target.to_owned();
            moving.created_at = now;
            moving
                .insert(conn, "INSERT")
                .ctx("Unable to copy shortcut")?;
        } else {
            let mut left = Bookmark::in_group(conn, &moving.group_id)?;
            left.retain(|row| row.id != moving.id);
            place(conn, &moving.group_id, &left, now)?;
        }
    }
    let at = index.clamp(0, arrived.len() as i64) as usize;
    arrived.insert(at, moving);
    place(conn, target, &arrived, now)
}

/// Renumbers one group's bookmarks in their current order.
fn renumber(conn: &Connection, group_id: &str) -> Sql<()> {
    let members = Bookmark::in_group(conn, group_id)?;
    let now = now_secs();
    with_tx(conn, "Unable to normalize favorite order", |tx| {
        place(tx, group_id, &members, now)
    })
}

/// Puts `members` in `group_id` at positions 0, 1, 2, … in the order given.
fn place(conn: &Connection, group_id: &str, members: &[Bookmark], now: i64) -> Sql<()> {
    for (position, bookmark) in members.iter().enumerate() {
        conn.execute(
            "UPDATE bookmarks SET group_id = ?1, position = ?2, updated_at = ?3 WHERE id = ?4",
            params![group_id, position as i64, now, bookmark.id],
        )
        .ctx("Unable to reorder favorites")?;
    }

    Ok(())
}

/// A bookmark path without trailing slashes; `/` and `~` stay
/// as they are. A blank path is refused.
pub(super) fn clean_path(path: &str) -> Result<String> {
    let trimmed = crate::paths::input(path);

    if trimmed.is_empty() {
        return Err(Error::bad_path(path));
    }

    if trimmed == "/" || trimmed == "~" {
        return Ok(trimmed.to_string());
    }

    Ok(trimmed.trim_end_matches('/').to_string())
}

/// The name a bookmark gets from its path: the last segment. `~` and an
/// empty path are "Home", and `/` is itself.
pub(super) fn name_for(path: &str) -> String {
    if path.starts_with('/') && path.trim_matches('/').is_empty() {
        return "/".to_string();
    }

    let path = path.trim_end_matches('/');

    if path.is_empty() || path == "~" {
        return "Home".to_string();
    }

    if let Some(rest) = path.strip_prefix("remote://") {
        return rest
            .split('/')
            .rfind(|part| !part.is_empty())
            .unwrap_or(rest)
            .to_string();
    }

    path.split('/')
        .rfind(|part| !part.is_empty() && *part != "~")
        .unwrap_or(path)
        .to_string()
}

/// A new id for a row of `R`: `prefix-` and 16 random lowercase letters
/// and digits, drawn again in the unlikely case one is taken. Ids made
/// before were hashes; they stay as they are.
fn fresh_id<R: Record>(conn: &Connection, prefix: &str) -> Sql<String> {
    let taken = format!("SELECT EXISTS(SELECT 1 FROM {} WHERE id = ?1)", R::TABLE);
    for _ in 0..8 {
        let id = format!("{prefix}-{}", paths::nonce(16).to_ascii_lowercase());
        let clash: bool = conn
            .query_row(&taken, [&id], |row| row.get(0))
            .ctx("Unable to read favorites")?;
        if !clash {
            return Ok(id);
        }
    }
    Err(Error::new(ErrorKind::Db, "Couldn't find a free id for a favorite.").into())
}

/// The text trimmed, unless that leaves it blank.
fn filled(value: Option<String>) -> Option<String> {
    value
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}
