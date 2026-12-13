//! Tests of the name index: eviction, expiry, and reuse by name-only
//! searches.

use std::fs;

use super::*;
use crate::search::category::Kind;
use crate::search::fixtures::{search_with, temp_root};
use crate::search::unified::{Plan, Scope, SearchOptions, SearchResults};

fn candidate(name: &str) -> Candidate {
    Candidate {
        name: name.to_string(),
        path: format!("/tmp/{name}"),
        parent: "/tmp".to_string(),
        kind: Kind::File,
        relative: name.to_string(),
        size: Some(1),
        modified: Some(1),
    }
}

fn insert_aged(index: &NameIndex, key: &str, age: Duration) {
    let taken = Instant::now()
        .checked_sub(age)
        .expect("monotonic clock is older than the test age");
    index.scans.lock().expect("index lock").insert(
        key.to_string(),
        Scan {
            taken,
            candidates: vec![candidate(key)],
        },
    );
}

fn keys(index: &NameIndex) -> Vec<String> {
    let mut keys = index
        .scans
        .lock()
        .expect("index lock")
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    keys.sort();
    keys
}

/// Fills every slot, `key-0` oldest.
fn fill(index: &NameIndex) {
    for slot in 0..SLOTS {
        let age_ms = 100 * (SLOTS - slot) as u64;
        insert_aged(index, &format!("key-{slot}"), Duration::from_millis(age_ms));
    }
}

#[test]
fn a_full_index_evicts_the_oldest_scan() {
    let index = NameIndex::default();
    fill(&index);

    index.store("new".to_string(), vec![candidate("new-file")]);

    assert_eq!(
        keys(&index),
        vec!["key-1", "key-2", "key-3", "key-4", "key-5", "key-6", "key-7", "new"]
    );
    assert!(index.lookup("key-0").is_none());
    assert_eq!(
        index
            .lookup("new")
            .expect("new entry")
            .iter()
            .map(|candidate| candidate.name.as_str())
            .collect::<Vec<_>>(),
        vec!["new-file"]
    );
}

#[test]
fn storing_a_key_again_in_a_full_index_replaces_it_and_evicts_nothing() {
    let index = NameIndex::default();
    fill(&index);

    index.store("key-7".to_string(), vec![candidate("replacement")]);

    assert_eq!(
        keys(&index),
        vec!["key-0", "key-1", "key-2", "key-3", "key-4", "key-5", "key-6", "key-7"]
    );
    assert_eq!(
        index.lookup("key-7").expect("replaced entry")[0].name,
        "replacement"
    );
}

#[test]
fn scans_older_than_their_lifetime_are_dropped() {
    let index = NameIndex::default();
    insert_aged(&index, "stale", LIFETIME + Duration::from_secs(1));
    insert_aged(&index, "fresh", LIFETIME - Duration::from_secs(1));

    assert!(index.lookup("stale").is_none());
    assert_eq!(keys(&index), vec!["fresh"]);
    assert!(index.lookup("fresh").is_some());
}

#[test]
fn stale_scans_free_their_slots_before_anything_is_evicted() {
    let index = NameIndex::default();
    fill(&index);
    insert_aged(&index, "key-0", LIFETIME + Duration::from_secs(1));

    index.store("new".to_string(), vec![candidate("new-file")]);

    assert_eq!(
        keys(&index),
        vec!["key-1", "key-2", "key-3", "key-4", "key-5", "key-6", "key-7", "new"]
    );
}

#[test]
fn name_only_searches_reuse_a_stored_scan_until_it_expires() {
    let root = temp_root("cache-reuse");
    fs::write(root.join("alpha-needle.txt"), "text").expect("first file");
    let index = NameIndex::default();
    let name_options = || SearchOptions {
        match_scope: Scope::Name,
        ..SearchOptions::default()
    };
    let names = |results: SearchResults| {
        let mut names = results
            .results
            .into_iter()
            .map(|hit| hit.name)
            .collect::<Vec<_>>();
        names.sort();
        names
    };

    let first = search_with(&root, "needle", name_options(), &index).expect("first search");
    assert_eq!(names(first), vec!["alpha-needle.txt"]);
    let default_reach = Plan::new(SearchOptions::default(), "needle")
        .expect("default plan")
        .reach;
    assert_eq!(
        keys(&index),
        vec![scan_key("local", &root.to_string_lossy(), &default_reach)],
        "the key matches a default search of the same root"
    );
    assert_eq!(
        keys(&index),
        vec![format!(
            "local\0{}\0hidden=false\0ignore=true\0files=true\0dirs=true\0links=false\0depth=None",
            root.to_string_lossy()
        )]
    );

    fs::write(root.join("beta-needle.txt"), "text").expect("second file");

    let cached = search_with(&root, "needle", name_options(), &index).expect("cached search");
    assert_eq!(cached.scanned_entries, 1);
    assert_eq!(names(cached), vec!["alpha-needle.txt"]);

    let with_content = search_with(
        &root,
        "needle",
        SearchOptions {
            match_scope: Scope::All,
            ..SearchOptions::default()
        },
        &index,
    )
    .expect("content search walks again");
    assert_eq!(
        names(with_content),
        vec!["alpha-needle.txt", "beta-needle.txt"]
    );

    let empty_name_query = search_with(&root, "", name_options(), &index)
        .expect("empty name query uses the cache too");
    assert_eq!(names(empty_name_query), vec!["alpha-needle.txt"]);

    for scan in index.scans.lock().expect("index lock").values_mut() {
        scan.taken = Instant::now()
            .checked_sub(LIFETIME + Duration::from_secs(1))
            .expect("monotonic clock is older than the lifetime");
    }
    let expired =
        search_with(&root, "needle", name_options(), &index).expect("search after expiry");
    assert_eq!(names(expired), vec!["alpha-needle.txt", "beta-needle.txt"]);

    let _ = fs::remove_dir_all(&root);
}
