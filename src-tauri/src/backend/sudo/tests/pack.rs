use std::fs;
use std::path::{Path, PathBuf};

use crate::archive::PackLevel;
use crate::backend::scratch::Scratch;
use crate::backend::sudo::pack::{clean_name, extraction_folder, shared_folder, zip_level};
use crate::error::ErrorKind;

#[test]
fn zip_compression_levels_map_to_zip_flags() {
    assert_eq!(zip_level(PackLevel::Fast), "-1");
    assert_eq!(zip_level(PackLevel::Balanced), "-6");
    assert_eq!(zip_level(PackLevel::Best), "-9");
}

#[test]
fn clean_names_replace_separators_and_trim_spaces_then_dots_once() {
    assert_eq!(clean_name("photos"), "photos");
    assert_eq!(clean_name("a/b\\c\0d"), "a_b_c_d");
    assert_eq!(clean_name("  spaced  "), "spaced");
    assert_eq!(clean_name(".hidden."), "hidden");
    assert_eq!(clean_name(" .hidden. "), "hidden");
    assert_eq!(clean_name(". x ."), " x ", "spaces inside the dots survive");
    assert_eq!(clean_name("..."), "");
    assert_eq!(clean_name("../up"), "_up");
    assert_eq!(clean_name(""), "");
}

#[test]
fn the_shared_folder_is_the_first_items_folder() {
    let folder = shared_folder(&[
        PathBuf::from("/srv/data/a.txt"),
        PathBuf::from("/srv/data/b"),
    ])
    .expect("same folder");
    assert_eq!(folder, PathBuf::from("/srv/data"));

    let relative = shared_folder(&[PathBuf::from("a.txt")]).expect("relative item");
    assert_eq!(relative, PathBuf::from(""));
}

#[test]
fn a_shared_folder_needs_items_in_one_folder() {
    let empty = shared_folder(&[]).expect_err("no items");
    assert_eq!(empty.kind, ErrorKind::InvalidInput);
    assert_eq!(empty.message, "Select at least one item to archive.");
    assert_eq!(empty.path, None);

    let root = shared_folder(&[PathBuf::from("/")]).expect_err("root has no parent");
    assert_eq!(root.kind, ErrorKind::InvalidInput);
    assert_eq!(root.message, "Unable to resolve the selected item folder.");
    assert_eq!(root.path.as_deref(), Some("/"));

    let mixed = shared_folder(&[
        PathBuf::from("/srv/a/one"),
        PathBuf::from("/srv/a/two"),
        PathBuf::from("/srv/b/three"),
    ])
    .expect_err("mixed folders");
    assert_eq!(mixed.kind, ErrorKind::InvalidInput);
    assert_eq!(mixed.message, "Selected items must be in the same folder.");
    assert_eq!(mixed.path.as_deref(), Some("/srv/b/three"));
}

/// Whether anything is at `path`, as the user sees it.
fn on_disk(path: &Path) -> crate::error::Result<bool> {
    Ok(path.exists() || path.is_symlink())
}

#[test]
fn extraction_folders_take_the_archive_stem_and_count_up_from_two() {
    let root = Scratch::new("extract-names");
    let archive = Path::new("/elsewhere/Photos.zip");

    let first = extraction_folder(&root, archive, on_disk).expect("first name");
    assert_eq!(first, root.join("Photos"));

    fs::create_dir(root.join("Photos")).expect("take first name");
    let second = extraction_folder(&root, archive, on_disk).expect("second name");
    assert_eq!(second, root.join("Photos 2"));

    fs::write(root.join("Photos 2"), "a file also blocks").expect("take second name");
    let third = extraction_folder(&root, archive, on_disk).expect("third name");
    assert_eq!(third, root.join("Photos 3"));
}

#[test]
fn extraction_folders_clean_the_stem_and_fall_back_to_archive() {
    let root = Scratch::new("extract-clean");

    assert_eq!(
        extraction_folder(&root, Path::new("/x/ .backup. .zip"), on_disk).expect("cleaned"),
        root.join("backup")
    );
    assert_eq!(
        extraction_folder(&root, Path::new("/x/....zip"), on_disk).expect("fallback"),
        root.join("Archive")
    );
    assert_eq!(
        extraction_folder(&root, Path::new("/x/.zip"), on_disk).expect("dot name"),
        root.join("zip"),
        "a file named .zip has the whole name as its stem"
    );
}

#[test]
fn extraction_gives_up_after_nine_hundred_ninety_nine_names() {
    let root = Scratch::new("extract-exhausted");
    fs::create_dir(root.join("Full")).expect("first name");
    for index in 2..1000 {
        fs::create_dir(root.join(format!("Full {index}"))).expect("numbered name");
    }

    let error = extraction_folder(&root, Path::new("/x/Full.zip"), on_disk)
        .expect_err("every name is taken");

    assert_eq!(error.kind, ErrorKind::Io);
    assert_eq!(
        error.message,
        "Unable to choose a unique extraction folder."
    );
    assert_eq!(error.path, Some(Scratch::text(&root)));
}
