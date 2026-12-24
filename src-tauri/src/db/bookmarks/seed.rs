//! What a new database starts with: the default group, recreated whenever it
//! is missing, and starter bookmarks, added once only.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::Connection;

use super::groups::BookmarkGroup;
use super::{renumber, Bookmark, DEFAULT_GROUP};
use crate::db::now_secs;
use crate::db::query::{meta_get, meta_put, with_tx, Context, Sql};

/// Set in `meta` once the starter bookmarks are added, so they never come
/// back after the user removes them.
pub(in crate::db) const SEEDED: &str = "bookmarks:seeded";

const DEFAULT_GROUP_NAME: &str = "Favorites";

// Keep the ids stable even when the desktop uses translated folder names.
const STARTERS: [(&str, &str, &str); 4] = [
    ("bookmark-home", "home", "#f5a22a"),
    ("bookmark-desktop", "columns", "#f5a22a"),
    ("bookmark-documents", "folder", "#5ca8ff"),
    ("bookmark-downloads", "download", "#31db68"),
];

type Folders = [Option<PathBuf>; 3];

#[cfg(all(target_os = "linux", not(test)))]
fn desktop_folders() -> Folders {
    use gio::glib::{
        home_dir, user_special_dir,
        UserDirectory::{Desktop, Documents, Downloads},
    };
    available(
        &home_dir(),
        [Desktop, Documents, Downloads].map(user_special_dir),
    )
}

#[cfg(not(any(target_os = "linux", test)))]
fn desktop_folders() -> Folders {
    [None, None, None]
}

// The move and group fixtures always start with the same four favourites.
#[cfg(test)]
fn desktop_folders() -> Folders {
    let home = crate::backend::scratch::Scratch::new("bookmark-home");
    let dirs = ["Desktop", "Documents", "Downloads"].map(|name| {
        let dir = home.join(name);
        std::fs::create_dir(&dir).unwrap();
        Some(dir)
    });
    available(&home, dirs)
}

/// Disabled XDG entries point to Home. Deduplicate by destination, but
/// keep the configured name and path, even for a symbolic link.
#[cfg(any(target_os = "linux", test))]
fn available(home: &Path, dirs: Folders) -> Folders {
    let mut seen = HashSet::from([home.canonicalize().unwrap_or_else(|_| home.to_owned())]);
    dirs.map(|dir| {
        let dir = dir?;
        if !dir.is_absolute() || !dir.is_dir() || !seen.insert(dir.canonicalize().ok()?) {
            return None;
        }
        Some(match dir.strip_prefix(home) {
            Ok(relative) => Path::new("~").join(relative),
            Err(_) => dir,
        })
    })
}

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

    let paths = [Some(PathBuf::from("~"))]
        .into_iter()
        .chain(desktop_folders());
    let now = now_secs();
    with_tx(
        conn,
        (
            "Unable to seed favorites",
            "Unable to save default favorites",
        ),
        |tx| {
            for (position, ((id, icon, color), path)) in STARTERS.into_iter().zip(paths).enumerate()
            {
                let Some(path) = path.as_deref().and_then(Path::to_str) else {
                    continue;
                };

                let bookmark = Bookmark {
                    id: id.to_string(),
                    group_id: DEFAULT_GROUP.to_string(),
                    name: super::name_for(path),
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

#[test]
fn translated_and_redirected_folders_are_kept_once_and_disabled_ones_skipped() {
    use crate::backend::scratch::Scratch;
    let root = Scratch::new("xdg");
    let home = root.join("home");
    let desktop = home.join("Bureau");
    let downloads = root.join("Mes téléchargements");
    std::fs::create_dir_all(&desktop).unwrap();
    std::fs::create_dir(&downloads).unwrap();
    let alias = home.join("Alias");
    std::os::unix::fs::symlink(&downloads, &alias).unwrap();
    assert_eq!(
        available(&home, [Some(desktop), Some(downloads.clone()), Some(alias)]),
        [Some("~/Bureau".into()), Some(downloads), None]
    );
    assert_eq!(
        available(&home, [Some(home.clone()), None, Some(home.join("Absent"))]),
        [None, None, None]
    );
}
