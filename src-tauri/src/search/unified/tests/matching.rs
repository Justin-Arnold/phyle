//! Tests of filters, combined name and content hits, and requests that
//! match nothing or are refused.

use std::fs;

use super::super::*;
use crate::error::ErrorKind;
use crate::search::category::Category;
use crate::search::fixtures::{search, temp_root};

#[test]
fn filters_apply_before_the_result_limit() {
    let root = temp_root("facets");
    fs::write(root.join("needle.rs"), b"rust").expect("write excluded file");
    fs::write(root.join("zzz-needle.txt"), b"text").expect("write included file");

    let results = search(
        &root,
        "needle",
        SearchOptions {
            limit: 1,
            match_scope: Scope::Name,
            categories: vec![Category::Document],
            extensions: vec![".TXT".to_string()],
            min_size_bytes: Some(4),
            max_size_bytes: Some(4),
            ..SearchOptions::default()
        },
    )
    .expect("run filtered search");

    assert_eq!(results.results.len(), 1);
    assert_eq!(results.results[0].name, "zzz-needle.txt");
    assert_eq!(results.results[0].category, Category::Document);
    assert_eq!(results.matched_entries, 1);
    assert_eq!(results.scanned_entries, 2);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_name_search_with_an_empty_query_lists_what_passes_the_filters() {
    let root = temp_root("facet-only");
    fs::write(root.join("selected.pdf"), b"12345678").expect("write selected document");
    fs::write(root.join("wrong-size.pdf"), b"123").expect("write wrong-size document");
    fs::write(root.join("wrong-category.png"), b"12345678").expect("write wrong-category image");

    let results = search(
        &root,
        "",
        SearchOptions {
            match_scope: Scope::Name,
            categories: vec![Category::Document],
            min_size_bytes: Some(8),
            max_size_bytes: Some(8),
            ..SearchOptions::default()
        },
    )
    .expect("run facet-only search");

    assert_eq!(results.results.len(), 1);
    assert_eq!(results.results[0].name, "selected.pdf");
    assert_eq!(results.results[0].category, Category::Document);
    assert_eq!(results.results[0].match_source, MatchedBy::Name);
    assert!(results.results[0].match_indices.is_empty());
    assert_eq!(results.matched_entries, 1);
    assert_eq!(results.scanned_entries, 3);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_name_and_content_match_is_one_hit_with_character_offsets() {
    let root = temp_root("combined");
    fs::write(
        root.join("café-needle.txt"),
        "préfix needle suffix\nsecond needle\n",
    )
    .expect("write combined search file");

    let results = search(
        &root,
        "needle",
        SearchOptions {
            match_scope: Scope::All,
            ..SearchOptions::default()
        },
    )
    .expect("run combined search");

    assert_eq!(results.results.len(), 1);
    assert_eq!(results.matched_entries, 1);
    let hit = &results.results[0];
    assert_eq!(hit.match_source, MatchedBy::Both);
    assert!(!hit.match_indices.is_empty());
    assert_eq!(hit.match_count, Some(2));
    let line_text = hit.line_text.as_deref().expect("content snippet");
    let needle_byte = line_text.find("needle").expect("needle in snippet");
    let expected_start = line_text[..needle_byte].chars().count();
    assert_eq!(hit.match_start, Some(expected_start));
    assert_eq!(
        hit.match_end,
        Some(expected_start + "needle".chars().count())
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn an_invalid_content_regex_is_refused_before_scanning() {
    let root = temp_root("regex");
    fs::write(root.join("note.txt"), "text").expect("write search file");

    let error = search(
        &root,
        "[",
        SearchOptions {
            match_scope: Scope::Content,
            regex: true,
            ..SearchOptions::default()
        },
    )
    .expect_err("invalid regex should fail");

    assert_eq!(error.kind, ErrorKind::SearchPattern);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_content_search_with_a_blank_query_returns_nothing() {
    let root = temp_root("blank-content-query");
    fs::write(root.join("needle.txt"), "needle").expect("file");

    let results = search(
        &root,
        "   ",
        SearchOptions {
            match_scope: Scope::Content,
            ..SearchOptions::default()
        },
    )
    .expect("blank content search");

    assert!(results.results.is_empty());
    assert_eq!(results.scanned_entries, 0);
    assert_eq!(results.matched_entries, 0);

    let _ = fs::remove_dir_all(&root);
}
