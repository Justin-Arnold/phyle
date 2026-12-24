//! One menu action or group drop, including the ordering changes, commits together.
use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::Connection;
use serde::Deserialize;

use super::{
    fresh_id, now_secs, place, with_tx, Bookmark, BookmarkGroup, Context, Db, Error, ErrorKind,
    Result, Sql, DEFAULT_GROUP, DEFAULT_ICON,
};
use crate::{location::Location, opened, paths};

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct FavoriteItem {
    pub path: String,
    pub name: String,
    pub is_file: bool,
}

/// Adding from a file pane or another app never moves a saved shortcut.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum FavoriteChange {
    Add {
        items: Vec<FavoriteItem>,
    },
    Drop {
        group: String,
        index: Option<usize>,
        items: Vec<FavoriteItem>,
    },
    Copy {
        id: String,
        group: String,
        index: i64,
    },
    Remove {
        ids: Vec<String>,
    },
}

impl Db {
    pub fn change_favorites(&self, change: FavoriteChange) -> Result<Vec<Bookmark>> {
        let home = paths::home()?;
        self.run(|conn| {
            with_tx(conn, "Unable to save favourites", |tx| {
                let now = now_secs();
                let mut affected = HashSet::new();
                match change {
                    FavoriteChange::Remove { ids } => {
                        for id in ids {
                            if let Some(saved) = Bookmark::with_id(tx, &id)? {
                                tx.execute("DELETE FROM bookmarks WHERE id = ?1", [id])
                                    .ctx("Unable to remove favourite")?;
                                affected.insert(saved.group_id);
                            }
                        }
                    }
                    FavoriteChange::Add { items } => {
                        insert_items(tx, &home, items, DEFAULT_GROUP, None, now)?;
                    }
                    FavoriteChange::Drop {
                        group,
                        items,
                        index,
                    } => {
                        insert_items(tx, &home, items, &group, index, now)?;
                    }
                    FavoriteChange::Copy { id, group, index } => {
                        if let Some(row) = Bookmark::with_id(tx, &id)? {
                            super::relocate(tx, row, &group, index, true)?;
                        }
                    }
                }
                for group in affected {
                    place(tx, &group, &Bookmark::in_group(tx, &group)?, now)?;
                }
                Bookmark::all(tx)
            })
        })
    }
}

/// Match the sidebar's expanded home and trailing slash rules without trimming filenames.
pub(super) fn key(path: &str, home: &Path) -> String {
    let path = path.trim_end_matches('/');
    if path == "~" {
        return home.to_string_lossy().into_owned();
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return home.join(rest).to_string_lossy().into_owned();
    }
    path.to_owned()
}

fn insert_items(
    tx: &Connection,
    home: &Path,
    items: Vec<FavoriteItem>,
    group: &str,
    index: Option<usize>,
    now: i64,
) -> Sql<()> {
    if BookmarkGroup::known(tx, Some(group))?.is_none() {
        return Err(Error::new(ErrorKind::Missing, "The group no longer exists.").into());
    }
    // Reuse the original spelling (including ~/…) across groups so older
    // databases can identify duplicate paths on rollback.
    let mut paths = HashMap::new();
    let mut seen = HashSet::new();
    for row in Bookmark::all(tx)? {
        let path = key(&row.path, home);
        if row.group_id == group {
            seen.insert(path.clone());
        }
        paths.insert(path, row.path);
    }
    let mut members = Bookmark::in_group(tx, group)?;
    let at = index.unwrap_or(members.len()).min(members.len());
    let mut added = Vec::new();
    for item in items {
        match Location::read(&item.path)? {
            Location::Local(path) if !path.is_absolute() || item.path.contains('\0') => {
                return Err(Error::bad_path(&item.path).into());
            }
            Location::Local(path) if opened::is_temporary_copy(&path) => {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "This is a temporary copy. Add the original to favourites in Phyle.",
                )
                .into());
            }
            Location::Archive(_) if item.is_file => {
                return Err(Error::new(
                    ErrorKind::InvalidInput,
                    "Extract the file from the archive before adding it to favourites.",
                )
                .into());
            }
            _ => {}
        }
        let path = key(&item.path, home);
        if !seen.insert(path.clone()) {
            continue;
        }
        let bookmark = Bookmark {
            id: fresh_id::<Bookmark>(tx, "bookmark")?,
            group_id: group.to_owned(),
            name: item.name,
            path: paths.remove(&path).unwrap_or(item.path),
            is_file: item.is_file,
            icon: if item.is_file { "file" } else { DEFAULT_ICON }.to_owned(),
            color: None,
            position: (at + added.len()) as i64,
            created_at: now,
            updated_at: now,
        };
        bookmark
            .insert(tx, "INSERT")
            .ctx("Unable to add shortcut")?;
        added.push(bookmark);
    }
    if !added.is_empty() && at < members.len() {
        members.splice(at..at, added);
        place(tx, group, &members, now)?;
    }
    Ok(())
}
