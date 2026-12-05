//! Tests of the local walker: ignore files, depth, and roots it refuses.

use std::fs;
use std::path::Path;

use crate::error::ErrorKind;
use crate::search::fixtures::{search, temp_root};
use crate::search::unified::{Scope, SearchOptions};

fn name_search(options: SearchOptions) -> SearchOptions {
    SearchOptions {
        match_scope: Scope::Name,
        ..options
    }
}

#[test]
fn a_root_level_ignore_file_is_not_honoured_but_a_nested_one_is() {
    let root = temp_root("ignore-files");
    fs::write(root.join(".ignore"), "root-needle.txt\n").expect("root ignore file");
    fs::write(root.join("root-needle.txt"), "needle").expect("root file");
    fs::create_dir_all(root.join("sub")).expect("sub folder");
    fs::write(root.join("sub").join(".ignore"), "sub-needle.txt\n").expect("sub ignore");
    fs::write(root.join("sub").join("sub-needle.txt"), "needle").expect("sub file");
    fs::write(root.join("sub").join("kept-needle.txt"), "needle").expect("kept file");

    let mut names = search(&root, "needle", name_search(SearchOptions::default()))
        .expect("run name search")
        .results
        .into_iter()
        .map(|hit| hit.name)
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names, vec!["kept-needle.txt", "root-needle.txt"]);

    let _ = fs::remove_dir_all(&root);
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|value| value.to_string())
        })
        .unwrap_or_default()
}

#[test]
fn walking_a_non_empty_root_with_ignore_files_turned_off_panics() {
    let root = temp_root("respect-ignore-off");
    fs::write(root.join("needle.txt"), "needle").expect("file");

    let panicked = std::panic::catch_unwind(|| {
        search(
            &root,
            "needle",
            name_search(SearchOptions {
                respect_ignore: false,
                ..SearchOptions::default()
            }),
        )
    })
    .expect_err("the search panics");
    assert_eq!(
        panic_message(panicked),
        "called `Option::unwrap()` on a `None` value"
    );

    let empty = temp_root("respect-ignore-off-empty");
    let results = search(
        &empty,
        "needle",
        SearchOptions {
            respect_ignore: false,
            ..SearchOptions::default()
        },
    )
    .expect("an empty root walks without panicking");
    assert!(results.results.is_empty());

    let _ = fs::remove_dir_all(&root);
    let _ = fs::remove_dir_all(&empty);
}

#[test]
fn a_depth_of_one_leaves_out_nested_entries() {
    let root = temp_root("depth");
    let nested = root.join("nested");
    fs::create_dir_all(&nested).expect("create nested folder");
    fs::write(root.join("direct-needle.txt"), "direct").expect("write direct file");
    fs::write(nested.join("deep-needle.txt"), "deep").expect("write nested file");

    let results = search(
        &root,
        "needle",
        name_search(SearchOptions {
            max_depth: Some(1),
            ..SearchOptions::default()
        }),
    )
    .expect("run direct-depth search");

    assert_eq!(results.results.len(), 1);
    assert_eq!(results.results[0].name, "direct-needle.txt");
    assert!(results
        .results
        .iter()
        .all(|hit| hit.name != "deep-needle.txt"));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn roots_that_are_not_local_folders_are_refused() {
    let root = temp_root("bad-roots");
    fs::write(root.join("file.txt"), "text").expect("file root");

    for uri in ["archive:///tmp/x.zip!/", "remote://server/folder"] {
        let error =
            search(Path::new(uri), "needle", SearchOptions::default()).expect_err("non-local root");
        assert_eq!(error.kind, ErrorKind::Unsupported, "{uri}");
        assert_eq!(
            error.message,
            "Fuzzy file search currently supports local folders only."
        );
        assert_eq!(error.path.as_deref(), Some(uri));
    }

    let file_error =
        search(&root.join("file.txt"), "needle", SearchOptions::default()).expect_err("file root");
    assert_eq!(file_error.kind, ErrorKind::NotAFolder);

    let missing_error = search(&root.join("missing"), "needle", SearchOptions::default())
        .expect_err("missing root");
    assert_eq!(missing_error.kind, ErrorKind::Io);
    assert!(missing_error
        .message
        .starts_with("Unable to read search root: "));

    let _ = fs::remove_dir_all(&root);
}
