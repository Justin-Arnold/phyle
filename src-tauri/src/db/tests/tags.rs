//! Color tags: setting, clearing, moving, and stamping listed entries.

use std::collections::HashMap;
use std::path::Path;

use super::{fresh, raw, reopen, Scratch};
use crate::db::Db;
use crate::model::{Entry, EntryKind};

fn tag(store: &Db, path: &str, color: Option<&str>) {
    store
        .set_tag(path.to_string(), color.map(str::to_string))
        .expect("set tag");
}

fn tags(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(path, color)| (path.to_string(), color.to_string()))
        .collect()
}

fn listed(path: &str, tag_color: Option<&str>) -> Entry {
    Entry {
        name: Path::new(path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default(),
        path: path.to_string(),
        kind: EntryKind::File,
        size: None,
        modified_at: None,
        is_hidden: false,
        is_symlink: false,
        is_readonly: false,
        tag_color: tag_color.map(str::to_string),
        error: None,
    }
}

#[test]
fn tags_are_set_and_cleared_and_survive_reopening() {
    let scratch = Scratch::new("file-tags-persist");

    {
        let store = fresh(&scratch);
        assert!(store.tags().is_empty());
        tag(&store, "/tmp/a", Some("red"));
        tag(&store, "/tmp/b", Some("blue"));
        tag(&store, "/tmp/a", Some("green"));
        tag(&store, "/tmp/b", None);
        tag(&store, "/tmp/never-tagged", None);
        assert_eq!(store.tags(), tags(&[("/tmp/a", "green")]));
    }

    let reopened = fresh(&scratch);
    assert_eq!(reopened.tags(), tags(&[("/tmp/a", "green")]));
}

#[test]
fn a_blank_tag_color_clears_the_tag() {
    let scratch = Scratch::new("file-tags-empty-color");
    let store = fresh(&scratch);

    tag(&store, "/tmp/a", Some("red"));
    tag(&store, "/tmp/b", Some("red"));
    tag(&store, "/tmp/a", Some(""));
    tag(&store, "/tmp/b", Some("  "));
    tag(&store, "/tmp/c", Some(""));

    assert_eq!(store.tags(), tags(&[]));
    drop(store);
    assert_eq!(reopen(&scratch).tags(), tags(&[]));
}

#[test]
fn blank_tags_saved_before_are_deleted_when_the_store_opens() {
    let scratch = Scratch::new("file-tags-blank-saved");
    let store = fresh(&scratch);
    tag(&store, "/tmp/kept", Some("green"));
    raw(&store)
        .execute(
            "INSERT INTO tags (path, color, updated_at) VALUES ('/tmp/a', '', 0), ('/tmp/b', ' ', 0)",
            [],
        )
        .expect("save blank tags as before");
    drop(store);

    let store = reopen(&scratch);
    assert_eq!(store.tags(), tags(&[("/tmp/kept", "green")]));
    let left: i64 = raw(&store)
        .query_row("SELECT COUNT(*) FROM tags", [], |row| row.get(0))
        .expect("count tags");
    assert_eq!(left, 1);
}

#[test]
fn tag_paths_are_matched_exactly_without_normalising() {
    let scratch = Scratch::new("file-tags-exact");
    let store = fresh(&scratch);

    tag(&store, "/tmp/a/", Some("red"));
    tag(&store, " /tmp/a", Some("blue"));
    tag(&store, "/tmp/a", None);

    assert_eq!(
        store.tags(),
        tags(&[("/tmp/a/", "red"), (" /tmp/a", "blue")])
    );
}

#[test]
fn moving_a_tag_moves_only_that_exact_path_not_its_children() {
    let scratch = Scratch::new("file-tags-move");

    {
        let store = fresh(&scratch);
        tag(&store, "/tmp/dir", Some("red"));
        tag(&store, "/tmp/dir/child.txt", Some("blue"));

        store
            .move_tag("/tmp/dir", "/tmp/moved")
            .expect("move dir tag");
    }

    let reopened = fresh(&scratch);
    assert_eq!(
        reopened.tags(),
        tags(&[("/tmp/moved", "red"), ("/tmp/dir/child.txt", "blue")])
    );
}

#[test]
fn moving_a_tag_onto_a_tagged_path_replaces_that_tag() {
    let scratch = Scratch::new("file-tags-move-overwrite");
    let store = fresh(&scratch);
    tag(&store, "/tmp/a", Some("red"));
    tag(&store, "/tmp/b", Some("blue"));

    store.move_tag("/tmp/a", "/tmp/b").expect("move a onto b");

    assert_eq!(store.tags(), tags(&[("/tmp/b", "red")]));
}

#[test]
fn moving_from_an_untagged_path_or_onto_the_same_path_changes_nothing() {
    let scratch = Scratch::new("file-tags-move-noop");
    let store = fresh(&scratch);
    tag(&store, "/tmp/b", Some("blue"));

    store
        .move_tag("/tmp/untagged", "/tmp/b")
        .expect("move untagged onto b");
    store
        .move_tag("/tmp/b", "/tmp/b")
        .expect("move b onto itself");

    assert_eq!(store.tags(), tags(&[("/tmp/b", "blue")]));
}

#[test]
fn stamping_entries_sets_tagged_ones_and_leaves_the_rest_alone() {
    let scratch = Scratch::new("file-tags-apply");
    let store = fresh(&scratch);
    tag(&store, "/tmp/a", Some("red"));
    tag(&store, "/tmp/b", Some("blue"));
    let mut entries = vec![
        listed("/tmp/a", None),
        listed("/tmp/b", Some("stale")),
        listed("/tmp/c", Some("green")),
        listed("/tmp/d", None),
    ];

    store.tag_entries(&mut entries);

    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.tag_color.as_deref())
            .collect::<Vec<_>>(),
        vec![Some("red"), Some("blue"), Some("green"), None]
    );
}

#[test]
fn stamping_entries_without_any_tags_leaves_them_alone() {
    let scratch = Scratch::new("file-tags-apply-empty");
    let store = fresh(&scratch);
    let mut entries = vec![listed("/tmp/a", Some("stale")), listed("/tmp/b", None)];

    store.tag_entries(&mut entries);

    assert_eq!(entries[0].tag_color.as_deref(), Some("stale"));
    assert_eq!(entries[1].tag_color, None);
}
