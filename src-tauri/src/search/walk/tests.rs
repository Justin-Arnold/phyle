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

/// A root with ignore files at its top and in a subfolder, in a git
/// repository so its `.gitignore` counts.
fn root_with_ignore_files(name: &str) -> std::path::PathBuf {
    let root = temp_root(name);
    fs::create_dir_all(root.join(".git")).expect("git folder");
    fs::write(root.join(".ignore"), "root-needle.txt\n").expect("root ignore file");
    fs::write(root.join(".gitignore"), "build/\n").expect("root gitignore");
    fs::write(root.join("root-needle.txt"), "needle").expect("root file");
    fs::create_dir_all(root.join("build")).expect("build folder");
    fs::write(root.join("build").join("built-needle.txt"), "needle").expect("built file");
    fs::create_dir_all(root.join("sub")).expect("sub folder");
    fs::write(root.join("sub").join(".ignore"), "sub-needle.txt\n").expect("sub ignore");
    fs::write(root.join("sub").join("sub-needle.txt"), "needle").expect("sub file");
    fs::write(root.join("sub").join("kept-needle.txt"), "needle").expect("kept file");
    root
}

fn found_names(root: &Path, options: SearchOptions) -> Vec<String> {
    let mut names = search(root, "needle", name_search(options))
        .expect("run name search")
        .results
        .into_iter()
        .map(|hit| hit.name)
        .collect::<Vec<_>>();
    names.sort();
    names
}

#[test]
fn ignore_files_at_the_root_and_below_are_honoured() {
    let root = root_with_ignore_files("ignore-files");

    assert_eq!(
        found_names(&root, SearchOptions::default()),
        vec!["kept-needle.txt"]
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn with_ignore_files_turned_off_everything_is_found() {
    let root = root_with_ignore_files("respect-ignore-off");
    let options = SearchOptions {
        respect_ignore: false,
        ..SearchOptions::default()
    };

    assert_eq!(
        found_names(&root, options.clone()),
        vec![
            "built-needle.txt",
            "kept-needle.txt",
            "root-needle.txt",
            "sub-needle.txt"
        ]
    );

    let empty = temp_root("respect-ignore-off-empty");
    let results = search(&empty, "needle", options).expect("search an empty root");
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
