//! Bookmark groups: adding them after the others, finding one by name, and
//! removing one with its bookmarks.

use super::bookmarks::{new_bookmark_in, numbered};
use super::{fresh, raw, Scratch};
use crate::db::Db;
use crate::error::ErrorKind;

fn group_names_and_positions(store: &Db) -> Vec<(String, i64)> {
    store
        .bookmark_groups()
        .expect("list groups")
        .into_iter()
        .map(|group| (group.name, group.position))
        .collect()
}

#[test]
fn a_new_group_has_its_name_trimmed_and_goes_after_the_others() {
    let scratch = Scratch::new("favorite-group-add");
    let store = fresh(&scratch);

    let work = store.add_group("  Work  ".to_string()).expect("add work");
    let games = store.add_group("Games".to_string()).expect("add games");

    assert_eq!(work.name, "Work");
    assert_eq!(work.position, 1);
    assert!(work.id.starts_with("bookmark-group-"));
    assert_eq!(work.created_at, work.updated_at);
    assert_eq!(games.position, 2);
    assert_ne!(games.id, work.id);
    assert_eq!(
        group_names_and_positions(&store),
        numbered(&["Favorites", "Work", "Games"])
    );
}

#[test]
fn groups_at_the_same_position_are_listed_by_name_ignoring_case() {
    let scratch = Scratch::new("favorite-group-ties");
    let store = fresh(&scratch);
    store.add_group("beta".to_string()).expect("add beta");
    store.add_group("Alpha".to_string()).expect("add alpha");
    raw(&store)
        .execute("UPDATE bookmark_groups SET position = 0", [])
        .expect("tie group positions");

    let names = store
        .bookmark_groups()
        .expect("list groups")
        .into_iter()
        .map(|group| group.name)
        .collect::<Vec<_>>();

    assert_eq!(names, vec!["Alpha", "beta", "Favorites"]);
}

#[test]
fn group_names_are_unique_and_renaming_preserves_identity() {
    let scratch = Scratch::new("favorite-group-duplicate");
    let store = fresh(&scratch);
    let work = store.add_group("Work".to_string()).expect("add work");

    for name in ["  WORK ", "favorites"] {
        assert_eq!(
            store.add_group(name.into()).unwrap_err().kind,
            ErrorKind::InvalidInput
        );
    }
    let rename = |name: &str| store.rename_group(work.id.clone(), name.into());
    for name in ["  ", " Favorites "] {
        assert_eq!(rename(name).unwrap_err().kind, ErrorKind::InvalidInput);
    }
    assert!(store
        .rename_group("favorites".into(), "Other".into())
        .is_err());
    let changed = rename(" WORK ").unwrap();
    assert_eq!(changed.id, work.id);
    assert_eq!(changed.name, "WORK");
    assert_eq!(changed.position, work.position);
    assert_eq!(rename(" Projects ").unwrap().name, "Projects");
    assert_eq!(store.bookmark_groups().expect("list groups").len(), 2);
}

#[test]
fn a_group_with_a_blank_name_is_refused() {
    let scratch = Scratch::new("favorite-group-blank");
    let store = fresh(&scratch);

    let error = store
        .add_group("   ".to_string())
        .expect_err("a blank group name should be refused");

    assert_eq!(error.kind, ErrorKind::InvalidInput);
    assert_eq!(error.message, "Sidebar group names cannot be empty.");
    assert_eq!(error.path, None);
}

#[test]
fn removing_a_group_deletes_its_bookmarks_instead_of_moving_them() {
    let scratch = Scratch::new("favorite-group-remove");
    let store = fresh(&scratch);
    let work = store.add_group("Work".to_string()).expect("add group");
    store
        .add_bookmark(new_bookmark_in("/srv/a", "A", &work.id))
        .expect("add a");
    store
        .move_bookmark("bookmark-home".to_string(), Some(work.id.clone()), 0)
        .expect("move home into work");

    store.remove_group(work.id.clone()).expect("remove group");

    assert_eq!(
        store
            .bookmark_groups()
            .expect("list groups")
            .into_iter()
            .map(|group| group.id)
            .collect::<Vec<_>>(),
        vec!["favorites"]
    );
    assert_eq!(
        store
            .bookmarks()
            .expect("list bookmarks")
            .into_iter()
            .map(|bookmark| (bookmark.group_id, bookmark.name))
            .collect::<Vec<_>>(),
        vec![
            ("favorites".to_string(), "Desktop".to_string()),
            ("favorites".to_string(), "Documents".to_string()),
            ("favorites".to_string(), "Downloads".to_string()),
        ]
    );
}

#[test]
fn removing_a_group_leaves_a_gap_in_the_other_groups_positions() {
    let scratch = Scratch::new("favorite-group-gap");
    let store = fresh(&scratch);
    let work = store.add_group("Work".to_string()).expect("add work");
    store.add_group("Games".to_string()).expect("add games");

    store
        .remove_group(format!("  {}  ", work.id))
        .expect("remove padded work id");
    let music = store.add_group("Music".to_string()).expect("add music");

    assert_eq!(music.position, 3);
    assert_eq!(
        group_names_and_positions(&store),
        vec![
            ("Favorites".to_string(), 0),
            ("Games".to_string(), 2),
            ("Music".to_string(), 3),
        ]
    );
}

#[test]
fn the_default_group_cannot_be_removed() {
    let scratch = Scratch::new("favorite-group-default");
    let store = fresh(&scratch);

    for id in ["favorites", " favorites ", "", "   "] {
        let error = store
            .remove_group(id.to_string())
            .expect_err("the default or a blank group should be refused");
        assert_eq!(error.kind, ErrorKind::InvalidInput);
        assert_eq!(
            error.message,
            "The default Favorites group cannot be removed."
        );
    }

    assert_eq!(store.bookmark_groups().expect("list groups").len(), 1);
    assert_eq!(store.bookmarks().expect("list bookmarks").len(), 4);
}

#[test]
fn removing_an_unknown_group_succeeds_without_changes() {
    let scratch = Scratch::new("favorite-group-unknown");
    let store = fresh(&scratch);

    store
        .remove_group("bookmark-group-missing".to_string())
        .expect("remove unknown group");

    assert_eq!(store.bookmark_groups().expect("list groups").len(), 1);
    assert_eq!(store.bookmarks().expect("list bookmarks").len(), 4);
}
