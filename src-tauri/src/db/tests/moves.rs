//! Moving bookmarks within and between groups, and where a moved bookmark
//! lands for each drop index.

use super::bookmarks::{numbered, positions_in};
use super::{fresh, Scratch};

const STARTERS: [&str; 4] = ["Home", "Desktop", "Documents", "Downloads"];

#[test]
fn moving_a_bookmark_down_its_group_puts_it_at_the_index_among_the_others() {
    let scratch = Scratch::new("favorite-move-down");
    let store = fresh(&scratch);

    let listed = store
        .move_bookmark("bookmark-home".to_string(), None, 2)
        .expect("move home");

    assert_eq!(
        listed
            .iter()
            .map(|bookmark| (bookmark.name.clone(), bookmark.position))
            .collect::<Vec<_>>(),
        numbered(&["Desktop", "Documents", "Home", "Downloads"])
    );
}

#[test]
fn moving_a_bookmark_up_its_group_puts_it_at_the_index() {
    let scratch = Scratch::new("favorite-move-up");
    let store = fresh(&scratch);

    store
        .move_bookmark("bookmark-documents".to_string(), None, 0)
        .expect("move documents");

    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&["Documents", "Home", "Desktop", "Downloads"])
    );
}

#[test]
fn moving_a_bookmark_past_the_end_puts_it_last() {
    let scratch = Scratch::new("favorite-move-past-end");
    let store = fresh(&scratch);

    store
        .move_bookmark("bookmark-home".to_string(), None, 4)
        .expect("move home to the end");
    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&["Desktop", "Documents", "Downloads", "Home"])
    );

    store
        .move_bookmark("bookmark-desktop".to_string(), None, 99)
        .expect("move desktop far past the end");
    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&["Documents", "Downloads", "Home", "Desktop"])
    );
}

#[test]
fn moving_a_bookmark_to_a_negative_index_puts_it_first() {
    let scratch = Scratch::new("favorite-move-negative");
    let store = fresh(&scratch);

    store
        .move_bookmark("bookmark-downloads".to_string(), None, -3)
        .expect("move downloads");

    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&["Downloads", "Home", "Desktop", "Documents"])
    );
}

#[test]
fn moving_a_bookmark_to_its_own_index_leaves_the_order_alone_and_the_next_moves_it_down_one() {
    let scratch = Scratch::new("favorite-move-noop");
    let store = fresh(&scratch);

    store
        .move_bookmark("bookmark-desktop".to_string(), None, 1)
        .expect("move desktop onto itself");
    assert_eq!(positions_in(&store, "favorites"), numbered(&STARTERS));

    store
        .move_bookmark("bookmark-desktop".to_string(), None, 2)
        .expect("move desktop one place down");
    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&["Home", "Documents", "Desktop", "Downloads"])
    );
}

#[test]
fn moving_a_bookmark_to_another_group_lands_it_at_the_clamped_index_and_renumbers_both() {
    let scratch = Scratch::new("favorite-move-across");
    let store = fresh(&scratch);
    let work = store.add_group("Work".to_string()).expect("add group");

    store
        .move_bookmark("bookmark-home".to_string(), Some(work.id.clone()), 5)
        .expect("move home into work");
    assert_eq!(positions_in(&store, &work.id), numbered(&["Home"]));
    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&["Desktop", "Documents", "Downloads"])
    );

    store
        .move_bookmark("bookmark-desktop".to_string(), Some(work.id.clone()), 0)
        .expect("move desktop to the front of work");
    store
        .move_bookmark("bookmark-documents".to_string(), Some(work.id.clone()), -3)
        .expect("move documents before the front of work");
    store
        .move_bookmark("bookmark-downloads".to_string(), Some(work.id.clone()), 2)
        .expect("move downloads into the middle of work");

    assert_eq!(
        positions_in(&store, &work.id),
        numbered(&["Documents", "Desktop", "Downloads", "Home"])
    );
    assert!(positions_in(&store, "favorites").is_empty());

    let listed = store
        .move_bookmark(
            "bookmark-home".to_string(),
            Some(" favorites ".to_string()),
            0,
        )
        .expect("move home back with a padded group id");
    assert_eq!(
        listed
            .iter()
            .map(|bookmark| (bookmark.group_id.as_str(), bookmark.name.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("favorites", "Home"),
            (work.id.as_str(), "Documents"),
            (work.id.as_str(), "Desktop"),
            (work.id.as_str(), "Downloads"),
        ]
    );
}

#[test]
fn moving_a_bookmark_to_an_unknown_group_keeps_it_in_its_own() {
    let scratch = Scratch::new("favorite-move-unknown-group");
    let store = fresh(&scratch);

    store
        .move_bookmark("bookmark-home".to_string(), Some("missing".to_string()), 3)
        .expect("move home to an unknown group");

    assert_eq!(
        positions_in(&store, "favorites"),
        numbered(&["Desktop", "Documents", "Downloads", "Home"])
    );
}

#[test]
fn moving_an_unknown_bookmark_returns_the_list_unchanged() {
    let scratch = Scratch::new("favorite-move-unknown");
    let store = fresh(&scratch);

    let listed = store
        .move_bookmark("bookmark-missing".to_string(), None, 0)
        .expect("move unknown bookmark");

    assert_eq!(
        listed
            .iter()
            .map(|bookmark| (bookmark.name.clone(), bookmark.position))
            .collect::<Vec<_>>(),
        numbered(&STARTERS)
    );
}
