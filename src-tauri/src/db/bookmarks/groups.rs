//! Bookmark groups: the named sections bookmarks sit in. The default group
//! always exists; others are added after it and leave a gap in the
//! positions when removed.

use rusqlite::{params, Connection, Row};
use serde::Serialize;

use super::{fresh_id, DEFAULT_GROUP};
use crate::db::query::{with_tx, Context, Record, Sql};
use crate::db::{now_secs, Db};
use crate::error::{Error, ErrorKind, Result};

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkGroup {
    pub id: String,
    pub name: String,
    #[serde(rename = "sortOrder")]
    pub position: i64,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Record for BookmarkGroup {
    const TABLE: &'static str = "bookmark_groups";
    const COLUMNS: &'static str = "id, name, position, created_at, updated_at";

    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            name: row.get(1)?,
            position: row.get(2)?,
            created_at: row.get(3)?,
            updated_at: row.get(4)?,
        })
    }
}

impl BookmarkGroup {
    /// Every group, by position, then name ignoring case.
    fn all(conn: &Connection) -> Sql<Vec<Self>> {
        Self::select_all(conn, "ORDER BY position ASC, name COLLATE NOCASE ASC", [])
            .ctx("Unable to read favorite groups")
    }

    fn with_id(conn: &Connection, id: &str) -> Sql<Option<Self>> {
        Self::select_one(conn, "WHERE id = ?1", [id]).ctx("Unable to read favorite group")
    }

    fn validate_name(conn: &Connection, name: &str, except: Option<&str>) -> Sql<()> {
        if name.is_empty() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Sidebar group names cannot be empty.",
            )
            .into());
        }
        let lower = name.to_lowercase();
        if Self::all(conn)?
            .iter()
            .any(|g| Some(g.id.as_str()) != except && g.name.trim().to_lowercase() == lower)
        {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "A group with this name already exists.",
            )
            .into());
        }
        Ok(())
    }

    /// The id given, trimmed, if there is one and that group exists.
    pub(super) fn known(conn: &Connection, id: Option<&str>) -> Sql<Option<String>> {
        let Some(id) = id.map(str::trim).filter(|id| !id.is_empty()) else {
            return Ok(None);
        };

        Ok(Self::with_id(conn, id)?.map(|group| group.id))
    }

    /// The position just past the last group.
    fn next_position(conn: &Connection) -> Sql<i64> {
        conn.query_row(
            "SELECT COALESCE(MAX(position), -1) + 1 FROM bookmark_groups",
            [],
            |row| row.get(0),
        )
        .ctx("Unable to read favorite group order")
    }

    /// Writes the group as a new row; `verb` is `INSERT` or
    /// `INSERT OR IGNORE`.
    pub(super) fn insert(&self, conn: &Connection, verb: &str) -> rusqlite::Result<usize> {
        Self::insert_row(
            conn,
            verb,
            params![
                self.id,
                self.name,
                self.position,
                self.created_at,
                self.updated_at
            ],
        )
    }
}

impl Db {
    pub fn bookmark_groups(&self) -> Result<Vec<BookmarkGroup>> {
        self.run(BookmarkGroup::all)
    }

    pub fn rename_group(&self, id: String, name: String) -> Result<BookmarkGroup> {
        self.run(|conn| {
            if id == DEFAULT_GROUP {
                return Err(
                    Error::new(ErrorKind::InvalidInput, "Favorites cannot be renamed.").into(),
                );
            }
            let name = name.trim();
            BookmarkGroup::validate_name(conn, name, Some(&id))?;
            let mut group = BookmarkGroup::with_id(conn, &id)?
                .ok_or_else(|| Error::new(ErrorKind::Missing, "The group no longer exists."))?;
            group.name = name.to_owned();
            group.updated_at = now_secs();
            conn.execute(
                "UPDATE bookmark_groups SET name = ?1, updated_at = ?2 WHERE id = ?3",
                params![group.name, group.updated_at, group.id],
            )
            .ctx("Unable to rename group")?;
            Ok(group)
        })
    }

    pub fn add_group(&self, name: String) -> Result<BookmarkGroup> {
        self.run(|conn| {
            let name = name.trim();
            BookmarkGroup::validate_name(conn, name, None)?;

            let now = now_secs();
            let group = BookmarkGroup {
                id: fresh_id::<BookmarkGroup>(conn, "bookmark-group")?,
                name: name.to_string(),
                position: BookmarkGroup::next_position(conn)?,
                created_at: now,
                updated_at: now,
            };
            group
                .insert(conn, "INSERT")
                .ctx("Unable to add favorite group")?;

            BookmarkGroup::with_id(conn, &group.id)?.ok_or_else(|| {
                Error::new(ErrorKind::Db, "Favorite group was not created.")
                    .at(group.name)
                    .into()
            })
        })
    }

    /// Removes a group and deletes its bookmarks with it. The default group,
    /// or a blank id, is refused; an unknown id changes nothing.
    pub fn remove_group(&self, id: String) -> Result<()> {
        self.run(|conn| {
            let id = id.trim();
            if id.is_empty() || id == DEFAULT_GROUP {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "The default Favorites group cannot be removed.",
                )
                .into());
            }

            if BookmarkGroup::with_id(conn, id)?.is_none() {
                return Ok(());
            }

            with_tx(
                conn,
                (
                    "Unable to remove favorite group",
                    "Unable to save favorite group changes",
                ),
                |tx| {
                    tx.execute("DELETE FROM bookmarks WHERE group_id = ?1", [id])
                        .ctx("Unable to remove favorite group shortcuts")?;
                    tx.execute("DELETE FROM bookmark_groups WHERE id = ?1", [id])
                        .ctx("Unable to remove favorite group")?;
                    Ok(())
                },
            )
        })
    }
}
