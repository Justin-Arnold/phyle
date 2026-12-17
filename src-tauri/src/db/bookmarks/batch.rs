//! One menu action or group drop, including the ordering changes, commits together.
use std::collections::{HashMap, HashSet};
use std::path::Path;

use rusqlite::{params, Connection};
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

/// A menu add keeps existing groups. Only an explicit drop moves a saved shortcut.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum FavoriteChange {
    Add {
        items: Vec<FavoriteItem>,
    },
    Drop {
        group: String,
        items: Vec<FavoriteItem>,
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
                        append(tx, &home, items, None, &mut affected, now)?;
                    }
                    FavoriteChange::Drop { group, items } => {
                        append(tx, &home, items, Some(&group), &mut affected, now)?;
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
fn key(path: &str, home: &Path) -> String {
    let path = path.trim_end_matches('/');
    if path == "~" {
        return home.to_string_lossy().into_owned();
    }
    if let Some(rest) = path.strip_prefix("~/") {
        return home.join(rest).to_string_lossy().into_owned();
    }
    path.to_owned()
}

fn append(
    tx: &Connection,
    home: &Path,
    items: Vec<FavoriteItem>,
    drop_group: Option<&str>,
    affected: &mut HashSet<String>,
    now: i64,
) -> Sql<()> {
    let group = drop_group.unwrap_or(DEFAULT_GROUP);
    if BookmarkGroup::known(tx, Some(group))?.is_none() {
        return Err(
            Error::new(ErrorKind::Missing, "The favourites group no longer exists.").into(),
        );
    }
    let mut saved: HashMap<_, _> = Bookmark::all(tx)?
        .into_iter()
        .map(|row| (key(&row.path, home), row))
        .collect();
    let mut seen = HashSet::new();
    let mut position = Bookmark::next_position(tx, group)?;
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
        if let Some(existing) = saved.remove(&path) {
            if drop_group.is_none() || existing.group_id == group {
                continue;
            }
            tx.execute(
                "UPDATE bookmarks SET group_id = ?1, position = ?2, updated_at = ?3 WHERE id = ?4",
                params![group, position, now, existing.id],
            )
            .ctx("Unable to move favourite")?;
            affected.insert(existing.group_id);
        } else {
            Bookmark {
                id: fresh_id::<Bookmark>(tx, "bookmark")?,
                group_id: group.to_owned(),
                name: item.name,
                path: item.path,
                is_file: item.is_file,
                icon: if item.is_file { "file" } else { DEFAULT_ICON }.to_owned(),
                color: None,
                position,
                created_at: now,
                updated_at: now,
            }
            .insert(tx, "INSERT")
            .ctx("Unable to add favourite")?;
        }
        position += 1;
    }
    Ok(())
}
