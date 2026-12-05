//! Tests of the request and results as the UI sends and reads them, and of
//! the checks a plan makes.

use super::super::plan::{content_cap, Plan, CONTENT_CAP};
use super::super::*;
use crate::error::ErrorKind;
use crate::search::category::{Category, Kind};

#[test]
fn the_content_size_limit_is_capped() {
    assert_eq!(content_cap(0), 1024);
    assert_eq!(content_cap(24 * 1024 * 1024), 24 * 1024 * 1024);
    assert_eq!(content_cap(512 * 1024 * 1024), CONTENT_CAP);

    let plan = Plan::new(
        SearchOptions {
            max_content_bytes: 512 * 1024 * 1024,
            ..SearchOptions::default()
        },
        "needle",
    )
    .expect("plan a capped search");
    assert_eq!(plan.max_content_bytes, CONTENT_CAP);
}

#[test]
fn options_accept_all_and_the_compatibility_aliases() {
    let all: SearchOptions = serde_json::from_value(serde_json::json!({
        "matchScope": "all",
        "categories": ["directory", "file"]
    }))
    .expect("deserialize canonical search options");
    assert_eq!(all.match_scope, Scope::All);
    assert_eq!(all.categories, vec![Category::Directory, Category::File]);

    let aliases: SearchOptions = serde_json::from_value(serde_json::json!({
        "matchScope": "both",
        "categories": ["folder", "other"]
    }))
    .expect("deserialize search option aliases");
    assert_eq!(aliases.match_scope, Scope::All);
    assert_eq!(
        aliases.categories,
        vec![Category::Directory, Category::File]
    );
}

#[test]
fn results_serialize_as_the_ui_reads_them() {
    let value = serde_json::to_value(SearchResults {
        results: vec![Hit {
            name: "notes.txt".to_string(),
            path: "/tmp/notes.txt".to_string(),
            parent_path: "/tmp".to_string(),
            kind: Kind::File,
            category: Category::Document,
            size: Some(42),
            modified_at: Some(7),
            match_source: MatchedBy::Both,
            match_indices: vec![0, 1],
            line_number: Some(3),
            line_text: Some("needle".to_string()),
            match_start: Some(0),
            match_end: Some(6),
            match_count: Some(1),
            score: 99,
        }],
        scanned_entries: 4,
        matched_entries: 1,
    })
    .expect("serialize results");
    let result = &value["results"][0];

    assert_eq!(value["scannedEntries"], 4);
    assert_eq!(value["matchedEntries"], 1);
    assert_eq!(result["parentPath"], "/tmp");
    assert_eq!(result["kind"], "file");
    assert_eq!(result["category"], "document");
    assert_eq!(result["matchSource"], "both");
    assert_eq!(result["matchIndices"], serde_json::json!([0, 1]));
    assert_eq!(result["matchStart"], 0);
    assert!(result.get("nameMatchIndices").is_none());
    assert_eq!(
        [Kind::Directory, Kind::Other, Kind::Symlink].map(|kind| serde_json::json!(kind)),
        ["directory", "other", "symlink"].map(|name| serde_json::json!(name))
    );
}

#[test]
fn reversed_filter_ranges_are_refused() {
    let size_error = Plan::new(
        SearchOptions {
            min_size_bytes: Some(10),
            max_size_bytes: Some(9),
            ..SearchOptions::default()
        },
        "needle",
    )
    .err()
    .expect("reversed size range should fail");
    let time_error = Plan::new(
        SearchOptions {
            modified_after: Some(10),
            modified_before: Some(9),
            ..SearchOptions::default()
        },
        "needle",
    )
    .err()
    .expect("reversed time range should fail");

    assert_eq!(size_error.kind, ErrorKind::InvalidInput);
    assert_eq!(time_error.kind, ErrorKind::InvalidInput);
}
