//! Recent folders: newest first, one row per path, at most fifty.

use std::thread::sleep;
use std::time::Duration;

use super::{count_rows, fresh, Scratch};
use crate::db::recents::KEPT;
use crate::db::Db;

/// Records a visit, then waits long enough for the next visit to get a later
/// millisecond.
fn visit(store: &Db, path: &str, name: &str) {
    store
        .push_recent(path.to_string(), name.to_string())
        .expect("record recent location");
    sleep(Duration::from_millis(2));
}

fn listed_paths(store: &Db) -> Vec<String> {
    store
        .recents()
        .expect("list recent locations")
        .into_iter()
        .map(|recent| recent.path)
        .collect()
}

#[test]
fn recents_are_deduplicated_ordered_capped_and_kept() {
    let scratch = Scratch::new("recent-locations");

    {
        let store = Db::open_at(scratch.file.clone()).expect("store should open");

        visit(&store, "/tmp/a", "a");
        visit(&store, "/tmp/b", "b");
        // Visiting a known path again moves it to the front without a copy.
        visit(&store, "/tmp/a", "a");
        assert_eq!(listed_paths(&store), vec!["/tmp/a", "/tmp/b"]);

        // Blank paths are ignored.
        store
            .push_recent("   ".to_string(), "blank".to_string())
            .expect("blank is a no-op");
        assert_eq!(store.recents().expect("list").len(), 2);

        store.remove_recent("/tmp/a".to_string()).expect("remove a");
        let after_remove = store.recents().expect("list after remove");
        assert_eq!(after_remove.len(), 1);
        assert_eq!(after_remove[0].path, "/tmp/b");
    }

    // Reopen to confirm they are kept, then check the cap and clearing.
    let store = Db::open_at(scratch.file.clone()).expect("store should reopen");
    assert_eq!(store.recents().expect("reload").len(), 1);

    for index in 0..(KEPT + 10) {
        store
            .push_recent(format!("/tmp/dir-{index}"), format!("dir-{index}"))
            .expect("record many");
    }

    assert_eq!(store.recents().expect("list capped").len() as i64, KEPT);

    store.clear_recents().expect("clear recents");
    assert!(store.recents().expect("list after clear").is_empty());
}

#[test]
fn a_recent_path_is_trimmed_but_its_name_is_kept_as_given() {
    let scratch = Scratch::new("recent-trim");
    let store = fresh(&scratch);

    store
        .push_recent("  /tmp/a  ".to_string(), " a ".to_string())
        .expect("record a");

    let recents = store.recents().expect("list recents");
    assert_eq!(recents.len(), 1);
    assert_eq!(recents[0].path, "/tmp/a");
    assert_eq!(recents[0].name, " a ");
    assert!(recents[0].visited_at > 1_000_000_000_000);
    store.push_recent("/tmp/a ".into(), "a ".into()).unwrap();
    assert_eq!(listed_paths(&store).len(), 2);
    assert!(listed_paths(&store).contains(&"/tmp/a ".to_string()));
}

#[test]
fn visiting_a_recent_path_again_renames_it_and_moves_it_first() {
    let scratch = Scratch::new("recent-rerecord");
    let store = fresh(&scratch);

    visit(&store, "/tmp/a", "first name");
    visit(&store, "/tmp/b", "b");
    visit(&store, "/tmp/c", "c");
    visit(&store, "/tmp/a", "second name");

    let recents = store.recents().expect("list recents");
    assert_eq!(
        recents
            .iter()
            .map(|recent| (recent.path.as_str(), recent.name.as_str()))
            .collect::<Vec<_>>(),
        vec![("/tmp/a", "second name"), ("/tmp/c", "c"), ("/tmp/b", "b")]
    );
    assert!(recents[0].visited_at > recents[1].visited_at);
}

#[test]
fn only_the_fifty_newest_recents_are_kept() {
    let scratch = Scratch::new("recent-cap");
    let store = fresh(&scratch);

    for index in 0..55 {
        visit(&store, &format!("/tmp/dir-{index}"), "dir");
    }

    let expected = (5..55)
        .rev()
        .map(|index| format!("/tmp/dir-{index}"))
        .collect::<Vec<_>>();
    assert_eq!(listed_paths(&store), expected);
    assert_eq!(count_rows(&store, "recents"), 50);
}

#[test]
fn removing_a_recent_needs_the_exact_path() {
    let scratch = Scratch::new("recent-remove-exact");
    let store = fresh(&scratch);
    visit(&store, "/tmp/a", "a");
    visit(&store, "/tmp/b", "b");

    store
        .remove_recent(" /tmp/a ".to_string())
        .expect("remove padded path");
    store
        .remove_recent("/tmp/missing".to_string())
        .expect("remove unknown path");
    assert_eq!(listed_paths(&store), vec!["/tmp/b", "/tmp/a"]);

    store
        .remove_recent("/tmp/a".to_string())
        .expect("remove exact path");
    assert_eq!(listed_paths(&store), vec!["/tmp/b"]);

    store.clear_recents().expect("clear recents");
    store.clear_recents().expect("clear empty recents");
    assert!(listed_paths(&store).is_empty());
}
