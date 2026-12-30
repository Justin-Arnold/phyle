//! Bookmarks: the starter set, adding and removing them, and how their names
//! and paths are tidied. Also the fixtures the move and group tests share.

use super::{fresh, raw, read_meta, Scratch};
use crate::db::bookmarks::{clean_path, name_for, Bookmark, SEEDED};
use crate::db::{Db, FavoriteChange, NewBookmark};
use crate::error::ErrorKind;

/// A bookmark for `path` with every other value left to its default.
pub(super) fn new_bookmark(path: &str) -> NewBookmark {
    NewBookmark {
        group_id: None,
        name: None,
        path: path.to_string(),
        icon: None,
        color: None,
        position: None,
    }
}

pub(super) fn new_bookmark_in(path: &str, name: &str, group_id: &str) -> NewBookmark {
    NewBookmark {
        group_id: Some(group_id.to_string()),
        name: Some(name.to_string()),
        ..new_bookmark(path)
    }
}

/// The names and positions in one group, as listed.
pub(super) fn positions_in(store: &Db, group_id: &str) -> Vec<(String, i64)> {
    store
        .bookmarks()
        .expect("list bookmarks")
        .into_iter()
        .filter(|bookmark| bookmark.group_id == group_id)
        .map(|bookmark| (bookmark.name, bookmark.position))
        .collect()
}

/// The names at positions 0, 1, 2, …
pub(super) fn numbered(names: &[&str]) -> Vec<(String, i64)> {
    names
        .iter()
        .enumerate()
        .map(|(index, name)| (name.to_string(), index as i64))
        .collect()
}

#[test]
fn a_fresh_store_has_the_favorites_group_and_four_starter_bookmarks() {
    let scratch = Scratch::new("seed-defaults");
    let store = fresh(&scratch);

    let groups = store.bookmark_groups().expect("list groups");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].id, "favorites");
    assert_eq!(groups[0].name, "Favorites");
    assert_eq!(groups[0].position, 0);

    let bookmarks = store
        .bookmarks()
        .expect("list bookmarks")
        .into_iter()
        .map(|bookmark| {
            (
                bookmark.id,
                bookmark.group_id,
                bookmark.name,
                bookmark.path,
                bookmark.icon,
                bookmark.color,
                bookmark.position,
            )
        })
        .collect::<Vec<_>>();
    let expected = [
        ("bookmark-home", "Home", "~", "home", "#f5a22a", 0),
        (
            "bookmark-desktop",
            "Desktop",
            "~/Desktop",
            "columns",
            "#f5a22a",
            1,
        ),
        (
            "bookmark-documents",
            "Documents",
            "~/Documents",
            "folder",
            "#5ca8ff",
            2,
        ),
        (
            "bookmark-downloads",
            "Downloads",
            "~/Downloads",
            "download",
            "#31db68",
            3,
        ),
    ]
    .into_iter()
    .map(|(id, name, path, icon, color, position)| {
        (
            id.to_string(),
            "favorites".to_string(),
            name.to_string(),
            path.to_string(),
            icon.to_string(),
            Some(color.to_string()),
            position,
        )
    })
    .collect::<Vec<_>>();
    assert_eq!(bookmarks, expected);

    assert_eq!(SEEDED, "bookmarks:seeded");
    assert_eq!(read_meta(&store, SEEDED).as_deref(), Some("1"));
}

#[test]
fn the_starter_bookmarks_are_added_only_once_even_after_they_are_removed() {
    let scratch = Scratch::new("seed-once");

    {
        let store = fresh(&scratch);
        for bookmark in store.bookmarks().expect("list bookmarks") {
            store.remove_bookmark(bookmark.id).expect("remove bookmark");
        }
        assert!(store.bookmarks().expect("list bookmarks").is_empty());
    }

    let reopened = fresh(&scratch);
    assert!(reopened
        .bookmarks()
        .expect("list bookmarks after reopen")
        .is_empty());
    assert_eq!(
        reopened
            .bookmark_groups()
            .expect("list groups after reopen")
            .len(),
        1
    );
}

#[test]
fn the_default_group_is_recreated_on_every_open() {
    let scratch = Scratch::new("seed-group-every-open");

    {
        let store = fresh(&scratch);
        raw(&store)
            .execute("DELETE FROM bookmark_groups WHERE id = 'favorites'", [])
            .expect("delete default group");
        assert!(store.bookmark_groups().expect("list groups").is_empty());
    }

    let reopened = fresh(&scratch);
    let groups = reopened.bookmark_groups().expect("list groups");
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].id, "favorites");
    assert_eq!(groups[0].name, "Favorites");
    assert_eq!(groups[0].position, 0);
    assert_eq!(reopened.bookmarks().expect("list bookmarks").len(), 4);
}

#[test]
fn adding_a_bookmark_trims_the_path_and_fills_in_name_icon_and_group() {
    let scratch = Scratch::new("favorite-defaults");
    let store = fresh(&scratch);

    let added = store
        .add_bookmark(new_bookmark("  /tmp/projects/  "))
        .expect("add bookmark");

    assert_eq!(added.path, "/tmp/projects");
    assert_eq!(added.name, "projects");
    assert_eq!(added.icon, "folder");
    assert_eq!(added.color, None);
    assert_eq!(added.group_id, "favorites");
    assert_eq!(added.position, 4);
    assert!(added.id.starts_with("bookmark-"));
    let again = store
        .add_bookmark(new_bookmark("/tmp/other"))
        .expect("add another bookmark");
    assert_ne!(again.id, added.id);
    assert_eq!(again.id.len(), "bookmark-".len() + 16);
    assert!(added.created_at > 0);
    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&[
            "Home",
            "Desktop",
            "Documents",
            "Downloads",
            "projects",
            "other"
        ])
    );
}

#[test]
fn adding_a_bookmark_trims_name_icon_and_color_and_treats_blank_ones_as_missing() {
    let scratch = Scratch::new("favorite-trimming");
    let store = fresh(&scratch);

    let named = store
        .add_bookmark(NewBookmark {
            group_id: Some("   ".to_string()),
            name: Some("  Code  ".to_string()),
            path: "/srv/code".to_string(),
            icon: Some("  star ".to_string()),
            color: Some("  #ff0000 ".to_string()),
            position: None,
        })
        .expect("add named bookmark");
    assert_eq!(named.name, "Code");
    assert_eq!(named.icon, "star");
    assert_eq!(named.color.as_deref(), Some("#ff0000"));
    assert_eq!(named.group_id, "favorites");

    let blank = store
        .add_bookmark(NewBookmark {
            group_id: Some("no-such-group".to_string()),
            name: Some("   ".to_string()),
            path: "/srv/blank".to_string(),
            icon: Some(" ".to_string()),
            color: Some("  ".to_string()),
            position: None,
        })
        .expect("add blank bookmark");
    assert_eq!(blank.name, "blank");
    assert_eq!(blank.icon, "folder");
    assert_eq!(blank.color, None);
    assert_eq!(blank.group_id, "favorites");
}

#[test]
fn duplicate_paths_are_independent_across_groups_and_unchanged_within_one() {
    let scratch = Scratch::new("favorite-duplicate");
    let store = fresh(&scratch);
    let work = store.add_group("Work".to_string()).expect("add group");

    let first = store
        .add_bookmark(NewBookmark {
            name: Some("Projects".to_string()),
            ..new_bookmark("/tmp/projects")
        })
        .expect("add bookmark");
    let duplicate = store
        .add_bookmark(NewBookmark {
            group_id: Some(work.id.clone()),
            name: Some("Other".to_string()),
            path: "/tmp/projects/".to_string(),
            icon: Some("star".to_string()),
            color: Some("#000000".to_string()),
            position: Some(0),
        })
        .expect("add duplicate bookmark");

    assert_ne!(duplicate.id, first.id);
    assert_eq!(duplicate.name, "Other");
    assert_eq!(duplicate.icon, "star");
    assert_eq!(duplicate.color.as_deref(), Some("#000000"));
    assert_eq!(duplicate.group_id, work.id);
    let again = store
        .add_bookmark(new_bookmark_in("/tmp/projects", "Ignored", &work.id))
        .unwrap();
    assert_eq!(again.id, duplicate.id);
    assert_eq!(again.name, "Other");
    assert_eq!(store.bookmarks().expect("list bookmarks").len(), 6);

    let home = store
        .add_bookmark(new_bookmark("~/"))
        .expect("add home again");
    assert_eq!(home.id, "bookmark-home");
    assert_eq!(store.bookmarks().expect("list bookmarks").len(), 6);
}

#[test]
fn renaming_one_shortcut_allows_matching_labels_and_survives_reopening() {
    let scratch = Scratch::new("rename-shortcut");
    let store = fresh(&scratch);
    let work = store.add_group("Work".into()).unwrap().id;
    let path = "/offline/projects";
    let original = store.add_bookmark(new_bookmark(path)).unwrap();
    let other = store
        .add_bookmark(new_bookmark_in(path, "Projects", &work))
        .unwrap();
    store
        .add_bookmark(new_bookmark_in("/elsewhere", "Code", &work))
        .unwrap();
    let renamed = store
        .rename_bookmark(other.id.clone(), " Code ".into())
        .unwrap();
    assert_eq!(renamed.id, other.id);
    assert_eq!(renamed.name, "Code");
    assert_eq!(renamed.path, path);
    assert_eq!(renamed.group_id, work);
    assert_eq!(renamed.position, other.position);
    assert_eq!(renamed.created_at, other.created_at);
    drop(store);

    let store = super::reopen(&scratch);
    assert_eq!(positions_in(&store, &work), numbered(&["Code", "Code"]));
    let saved = store.bookmarks().unwrap();
    let first = saved.iter().find(|row| row.id == original.id).unwrap();
    assert_eq!(first.name, original.name);
    assert_eq!(first.path, path);
}

#[test]
fn rejected_shortcut_renames_leave_the_saved_label_intact() {
    let scratch = Scratch::new("reject-shortcut-rename");
    let store = fresh(&scratch);
    let id = store.add_bookmark(new_bookmark("/offline")).unwrap().id;
    let before = serde_json::to_value(store.bookmarks().unwrap()).unwrap();
    let rename = |id: &str, name: &str| {
        store
            .rename_bookmark(id.into(), name.into())
            .unwrap_err()
            .kind
    };
    assert_eq!(rename(&id, "   "), ErrorKind::InvalidInput);
    assert_eq!(rename("absent", "Changed"), ErrorKind::Missing);
    raw(&store)
        .execute_batch(
            "CREATE TEMP TRIGGER fail_rename BEFORE UPDATE OF name ON bookmarks
             BEGIN SELECT RAISE(ABORT, 'rename failed'); END;",
        )
        .unwrap();
    assert_eq!(rename(&id, "Changed"), ErrorKind::Db);
    assert_eq!(
        serde_json::to_value(store.bookmarks().unwrap()).unwrap(),
        before
    );
}

#[test]
fn adding_a_bookmark_with_a_blank_path_is_refused() {
    let scratch = Scratch::new("favorite-blank-path");
    let store = fresh(&scratch);

    let error = store
        .add_bookmark(new_bookmark("   "))
        .expect_err("a blank path should be refused");

    assert_eq!(error.kind, ErrorKind::InvalidPath);
    assert_eq!(error.message, "Path is empty or invalid.");
    assert_eq!(error.path.as_deref(), Some("   "));
    assert_eq!(store.bookmarks().expect("list bookmarks").len(), 4);
}

#[test]
fn a_bookmark_of_only_slashes_saves_an_empty_path_named_home() {
    let scratch = Scratch::new("favorite-only-slashes");
    let store = fresh(&scratch);

    let added = store
        .add_bookmark(new_bookmark("///"))
        .expect("add slashes bookmark");

    assert_eq!(added.path, "");
    assert_eq!(added.name, "Home");
}

#[test]
fn a_bookmark_of_the_root_folder_is_named_slash() {
    let scratch = Scratch::new("favorite-root");
    let store = fresh(&scratch);

    let added = store
        .add_bookmark(new_bookmark("/"))
        .expect("add root bookmark");

    assert_eq!(added.path, "/");
    assert_eq!(added.name, "/");
}

#[test]
fn bookmark_names_come_from_the_last_path_segment() {
    assert_eq!(name_for("~"), "Home");
    assert_eq!(name_for(""), "Home");
    assert_eq!(name_for("/"), "/");
    assert_eq!(name_for("//"), "/");
    assert_eq!(name_for("~/Music"), "Music");
    assert_eq!(name_for("/tmp/projects/"), "projects");
    assert_eq!(name_for("relative/dir"), "dir");
    assert_eq!(name_for("remote://nas/media/films"), "films");
    assert_eq!(name_for("remote://nas"), "nas");
    assert_eq!(name_for("remote://nas/"), "nas");
    assert_eq!(name_for("~/~"), "~/~");
}

#[test]
fn bookmark_paths_are_trimmed_and_lose_trailing_slashes_except_root_and_home() {
    assert_eq!(clean_path(" /tmp/a/ ").expect("path"), "/tmp/a");
    assert_eq!(clean_path("/tmp/a ").expect("path"), "/tmp/a ");
    assert_eq!(clean_path("/tmp/a//").expect("path"), "/tmp/a");
    assert_eq!(clean_path(" / ").expect("path"), "/");
    assert_eq!(clean_path("~").expect("path"), "~");
    assert_eq!(clean_path("~/").expect("path"), "~");
    assert_eq!(clean_path("remote://nas/").expect("path"), "remote://nas");
    assert!(clean_path("").is_err());
}

#[test]
fn a_bookmark_added_at_a_position_is_placed_by_it_then_renumbered() {
    let scratch = Scratch::new("favorite-explicit-order");
    let store = fresh(&scratch);

    let first = store
        .add_bookmark(NewBookmark {
            name: Some("Alpha".to_string()),
            position: Some(-5),
            ..new_bookmark("/tmp/alpha")
        })
        .expect("add alpha");
    assert_eq!(first.position, 0);

    let tied = store
        .add_bookmark(NewBookmark {
            name: Some("Charlie".to_string()),
            position: Some(1),
            ..new_bookmark("/tmp/charlie")
        })
        .expect("add charlie");
    assert_eq!(tied.position, 1);

    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&[
            "Alpha",
            "Charlie",
            "Home",
            "Desktop",
            "Documents",
            "Downloads"
        ])
    );
}

#[test]
fn removing_a_bookmark_renumbers_the_rest_of_its_group() {
    let scratch = Scratch::new("favorite-remove");
    let store = fresh(&scratch);

    store
        .remove_bookmark("bookmark-desktop".to_string())
        .expect("remove desktop");

    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&["Home", "Documents", "Downloads"])
    );
}

#[test]
fn removing_an_unknown_bookmark_changes_nothing() {
    let scratch = Scratch::new("favorite-remove-unknown");
    let store = fresh(&scratch);

    store
        .remove_bookmark("bookmark-missing".to_string())
        .expect("remove unknown bookmark");

    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&["Home", "Desktop", "Documents", "Downloads"])
    );
}

#[test]
fn bookmarks_are_listed_in_group_position_order() {
    let scratch = Scratch::new("favorite-list-order");
    let store = fresh(&scratch);
    let work = store.add_group("Work".to_string()).expect("add group");
    assert!(work.id.starts_with("bookmark-group-"));
    assert_eq!(work.position, 1);
    store
        .add_bookmark(new_bookmark_in("/srv/work", "Work Files", &work.id))
        .expect("add work bookmark");

    let names = store
        .bookmarks()
        .expect("list bookmarks")
        .into_iter()
        .map(|bookmark| bookmark.name)
        .collect::<Vec<_>>();

    assert_eq!(
        names,
        vec!["Home", "Desktop", "Documents", "Downloads", "Work Files"]
    );
}

#[test]
fn listing_one_group_returns_only_its_bookmarks_in_order() {
    let scratch = Scratch::new("favorite-list-in-group");
    let store = fresh(&scratch);
    let work = store.add_group("Work".to_string()).expect("add group");
    store
        .add_bookmark(new_bookmark_in("/srv/b", "beta", &work.id))
        .expect("add beta");
    store
        .add_bookmark(new_bookmark_in("/srv/a", "Alpha", &work.id))
        .expect("add alpha");

    let conn = raw(&store);
    let in_work = Bookmark::in_group(&conn, &work.id)
        .expect("list work bookmarks")
        .into_iter()
        .map(|bookmark| (bookmark.name, bookmark.position))
        .collect::<Vec<_>>();
    let in_missing = Bookmark::in_group(&conn, "missing").expect("list missing group");

    assert_eq!(in_work, numbered(&["beta", "Alpha"]));
    assert!(in_missing.is_empty());
}

fn change(value: serde_json::Value) -> FavoriteChange {
    serde_json::from_value(value).expect("a change from the sidebar")
}

#[test]
fn menu_adds_and_drops_match_home_within_each_group_only() {
    use serde_json::json;
    let scratch = Scratch::new("mixed-favourites");
    let store = fresh(&scratch);
    let work = store.add_group("Work".into()).unwrap().id;
    let home = crate::paths::home().unwrap();
    let docs = json!({"name":"Documents", "path":home.join("Documents"),"isFile":false});
    let file = json!({"name":"notes ", "path":"/tmp/notes ","isFile":true});
    let remote = json!({"name":"notes", "path":"remote://nas/docs/notes","isFile":true});
    let saved = store
        .change_favorites(change(
            json!({"action":"drop","group":work,"items":[docs,file]}),
        ))
        .unwrap();
    assert_eq!(saved.len(), 6);
    assert_eq!(
        positions_in(&store, &work),
        numbered(&["Documents", "notes "])
    );
    let listed = store
        .change_favorites(change(
            json!({"action":"add","items":[docs,file,remote,remote]}),
        ))
        .unwrap();
    assert_eq!(listed.len(), 8);
    assert_eq!(
        positions_in(&store, &work),
        numbered(&["Documents", "notes "])
    );
    assert!(listed.iter().any(|b| b.path == "/tmp/notes " && b.is_file));
    assert!(listed
        .iter()
        .any(|b| b.path == "remote://nas/docs/notes" && b.is_file));
    let ids = listed
        .into_iter()
        .filter(|b| b.is_file)
        .map(|b| b.id)
        .collect();
    let left = store
        .change_favorites(FavoriteChange::Remove { ids })
        .unwrap();
    assert_eq!(left.len(), 5);
    assert_eq!(positions_in(&store, &work), numbered(&["Documents"]));
}

#[test]
fn shortcut_copy_and_positioned_drop_preserve_the_original_and_skip_duplicates() {
    use serde_json::json;
    let scratch = Scratch::new("copy-shortcuts");
    let store = fresh(&scratch);
    let work = store.add_group("Work".into()).unwrap().id;
    let personal = store.add_group("Personal".into()).unwrap().id;
    let first = store
        .add_bookmark(new_bookmark_in("/done", "Done", &work))
        .unwrap();
    let copy = |group: &str| {
        store
            .change_favorites(FavoriteChange::Copy {
                id: "bookmark-home".into(),
                group: group.into(),
                index: 0,
            })
            .unwrap()
    };
    copy(&work);
    copy(&personal);
    let listed = copy(&work);
    let homes: Vec<_> = listed.iter().filter(|b| b.path == "~").collect();
    assert_eq!(homes.len(), 3);
    assert_ne!(homes[0].id, homes[1].id);
    assert!(homes
        .iter()
        .all(|b| b.icon == "home" && b.color == homes[0].color));
    store
        .move_bookmark("bookmark-home".into(), Some(work.clone()), 1)
        .unwrap();
    assert_eq!(positions_in(&store, &work), numbered(&["Home", "Done"]));
    assert_eq!(positions_in(&store, "favorites").len(), 4);
    store
        .change_favorites(change(
            json!({"action":"drop","group":work,"index":1,"items":[
                {"name":"Already there","path":first.path,"isFile":false},
                {"name":"A","path":"/a","isFile":true},
                {"name":"B","path":"/b","isFile":false}
            ]}),
        ))
        .unwrap();
    assert_eq!(
        positions_in(&store, &work),
        numbered(&["Home", "A", "B", "Done"])
    );
    store.remove_group(work).unwrap();
    assert_eq!(positions_in(&store, &personal), numbered(&["Home"]));
    assert_eq!(positions_in(&store, "favorites").len(), 4);
}

#[test]
fn failed_add_drop_and_remove_leave_all_groups_unchanged_after_reopening() {
    use serde_json::json;
    let scratch = Scratch::new("rollback-favourites");
    let store = fresh(&scratch);
    let work = store.add_group("Work".into()).unwrap().id;
    let first = store.add_bookmark(new_bookmark("/a")).unwrap();
    let second = store
        .add_bookmark(new_bookmark_in("/b", "b", &work))
        .unwrap();
    let before = serde_json::to_value(store.bookmarks().unwrap()).unwrap();
    raw(&store)
        .execute_batch(
            "
        CREATE TEMP TRIGGER fail_add BEFORE INSERT ON bookmarks WHEN NEW.path='/bad'
        BEGIN SELECT RAISE(ABORT, 'add failed'); END;
        CREATE TEMP TRIGGER fail_remove BEFORE DELETE ON bookmarks WHEN OLD.path='/b'
        BEGIN SELECT RAISE(ABORT, 'remove failed'); END;",
        )
        .unwrap();
    let bad = json!({"name":"bad","path":"/bad","isFile":true});
    let new = json!({"name":"new","path":"/new","isFile":true});
    let folder = json!({"name":"a","path":"/a","isFile":false});
    for request in [
        json!({"action":"add","items":[new,bad]}),
        json!({"action":"drop","group":work,"items":[folder,bad]}),
        json!({"action":"remove","ids":[first.id,second.id]}),
        json!({"action":"add","items":[new,{"name":"a","path":"archive:///tmp/x.zip!/a","isFile":true}]}),
    ] {
        assert!(store.change_favorites(change(request)).is_err());
        assert_eq!(
            serde_json::to_value(store.bookmarks().unwrap()).unwrap(),
            before
        );
    }
    drop(store);
    let store = super::reopen(&scratch);
    assert_eq!(
        serde_json::to_value(store.bookmarks().unwrap()).unwrap(),
        before
    );
    assert_eq!(
        store
            .change_favorites(FavoriteChange::Remove {
                ids: vec![first.id, second.id]
            })
            .unwrap()
            .len(),
        4
    );
}

#[test]
fn a_temporary_copy_rejects_the_entire_group_drop() {
    use crate::opened;
    use serde_json::json;
    let scratch = Scratch::new("temporary-favourite");
    let store = fresh(&scratch);
    let copy = opened::new_folder(opened::Kind::Remote, None)
        .unwrap()
        .join("notes.md");
    let request = change(json!({"action":"drop","group":"favorites","items":[
        {"path":"/tmp/ordinary.txt","name":"ordinary.txt","isFile":true},
        {"path":copy,"name":"notes.md","isFile":true}
    ]}));
    let result = store.change_favorites(request);
    opened::discard(&copy);
    assert_eq!(result.unwrap_err().kind, ErrorKind::InvalidInput);
    assert_eq!(store.bookmarks().unwrap().len(), 4);
}
