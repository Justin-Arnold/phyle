//! What a new database starts with: the default group, recreated whenever it
//! is missing, and four starter bookmarks, added once only.

use rusqlite::Connection;

use super::groups::BookmarkGroup;
use super::{renumber, Bookmark, DEFAULT_GROUP};
use crate::db::now_secs;
use crate::db::query::{meta_get, meta_put, with_tx, Context, Sql};

/// Set in `meta` once the starter bookmarks are added, so they never come
/// back after the user removes them.
pub(in crate::db) const SEEDED: &str = "bookmarks:seeded";

const DEFAULT_GROUP_NAME: &str = "Favorites";

/// The starter bookmarks: id, name, path, icon and color. The icons are
/// names the UI draws.
const STARTERS: [(&str, &str, &str, &str, &str); 4] = [
    ("bookmark-home", "Home", "~", "home", "#f5a22a"),
    (
        "bookmark-desktop",
        "Desktop",
        "~/Desktop",
        "columns",
        "#f5a22a",
    ),
    (
        "bookmark-documents",
        "Documents",
        "~/Documents",
        "folder",
        "#5ca8ff",
    ),
    (
        "bookmark-downloads",
        "Downloads",
        "~/Downloads",
        "download",
        "#31db68",
    ),
];

/// Adds the default group if it is missing. Runs on every open.
pub(in crate::db) fn seed_group(conn: &Connection) -> Sql<()> {
    let now = now_secs();
    let group = BookmarkGroup {
        id: DEFAULT_GROUP.to_string(),
        name: DEFAULT_GROUP_NAME.to_string(),
        position: 0,
        created_at: now,
        updated_at: now,
    };

    group
        .insert(conn, "INSERT OR IGNORE")
        .ctx("Unable to seed favorite groups")?;
    Ok(())
}

/// Adds the starter bookmarks to the default group, unless they were added
/// before.
pub(in crate::db) fn seed_bookmarks(conn: &Connection) -> Sql<()> {
    if meta_get(conn, SEEDED)
        .ctx("Unable to read app store metadata")?
        .is_some()
    {
        return Ok(());
    }

    let now = now_secs();
    with_tx(
        conn,
        (
            "Unable to seed favorites",
            "Unable to save default favorites",
        ),
        |tx| {
            for (position, (id, name, path, icon, color)) in STARTERS.into_iter().enumerate() {
                let bookmark = Bookmark {
                    id: id.to_string(),
                    group_id: DEFAULT_GROUP.to_string(),
                    name: name.to_string(),
                    path: path.to_string(),
                    is_file: false,
                    icon: icon.to_string(),
                    color: Some(color.to_string()),
                    position: position as i64,
                    created_at: now,
                    updated_at: now,
                };
                bookmark
                    .insert(tx, "INSERT OR IGNORE")
                    .ctx("Unable to seed favorites")?;
            }

            meta_put(tx, SEEDED, "1").ctx("Unable to save app store metadata")?;
            Ok(())
        },
    )?;

    renumber(conn, DEFAULT_GROUP)
}
