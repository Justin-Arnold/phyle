//! Tests for choosing the folders to watch and the folders a change concerns.

use super::*;
use notify::event::{AccessKind, CreateKind, ModifyKind, RemoveKind};
use std::fs;
use std::path::Path;

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("phyle-watch-{label}-{}", paths::nonce(10)));
    fs::create_dir_all(&root).expect("create temp root");
    root
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn watched(paths: &[&str]) -> HashSet<PathBuf> {
    paths.iter().map(PathBuf::from).collect()
}

fn sorted(mut paths: Vec<PathBuf>) -> Vec<PathBuf> {
    paths.sort();
    paths
}

#[test]
fn normalizing_watch_paths_keeps_existing_local_folders_in_order() {
    let root = temp_root("normalize");
    let first = root.join("first");
    let second = root.join("second");
    fs::create_dir_all(&first).expect("create first");
    fs::create_dir_all(&second).expect("create second");

    let normalized = watchable(vec![
        format!("  {}  ", path_string(&second)),
        path_string(&first),
    ])
    .expect("normalize");

    assert_eq!(normalized, vec![second, first]);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn normalizing_watch_paths_skips_blank_remote_archive_missing_and_file_paths() {
    let root = temp_root("normalize-skip");
    let folder = root.join("folder");
    let file = root.join("file.txt");
    fs::create_dir_all(&folder).expect("create folder");
    fs::write(&file, b"x").expect("write file");

    let normalized = watchable(vec![
        String::new(),
        "   ".to_string(),
        "remote://nas/docs".to_string(),
        format!("archive://{}!/inner", path_string(&root.join("bundle.zip"))),
        path_string(&root.join("missing")),
        path_string(&file),
        path_string(&folder),
    ])
    .expect("normalize");

    assert_eq!(normalized, vec![folder]);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn normalizing_watch_paths_drops_repeats_including_a_trailing_slash_form() {
    let root = temp_root("normalize-dedupe");

    let normalized = watchable(vec![
        path_string(&root),
        format!("{}/", path_string(&root)),
        path_string(&root),
    ])
    .expect("normalize");

    assert_eq!(normalized, vec![root.clone()]);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn normalizing_watch_paths_keeps_a_symlinked_folder_under_its_link_path() {
    let root = temp_root("normalize-symlink");
    let target = root.join("target");
    let link = root.join("link");
    fs::create_dir_all(&target).expect("create target");
    std::os::unix::fs::symlink(&target, &link).expect("create symlink");

    let normalized = watchable(vec![path_string(&link), path_string(&target)]).expect("normalize");

    assert_eq!(normalized, vec![link, target]);
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn normalizing_watch_paths_expands_the_home_folder() {
    let home = paths::home().expect("home directory");
    assert!(home.is_dir(), "the test needs an existing home folder");

    let normalized = watchable(vec!["~".to_string(), path_string(&home)]).expect("normalize");

    assert_eq!(normalized, vec![home]);
    assert!(watchable(Vec::new()).expect("normalize empty").is_empty());
}

#[test]
fn an_event_without_paths_affects_every_watched_folder() {
    let directories = watched(&["/a", "/b"]);

    assert_eq!(
        sorted(affected(&[], &directories)),
        vec![PathBuf::from("/a"), PathBuf::from("/b")]
    );
}

#[test]
fn an_event_affects_the_folder_itself_its_parent_and_any_watched_ancestor() {
    let directories = watched(&["/a", "/a/b", "/c"]);

    assert_eq!(
        sorted(affected(&[PathBuf::from("/a")], &directories)),
        vec![PathBuf::from("/a")]
    );
    assert_eq!(
        sorted(affected(&[PathBuf::from("/a/file.txt")], &directories)),
        vec![PathBuf::from("/a")]
    );
    assert_eq!(
        sorted(affected(
            &[PathBuf::from("/a/b/deep/file.txt")],
            &directories
        )),
        vec![PathBuf::from("/a"), PathBuf::from("/a/b")]
    );
    assert_eq!(
        sorted(affected(
            &[PathBuf::from("/a/x.txt"), PathBuf::from("/c/y.txt")],
            &directories
        )),
        vec![PathBuf::from("/a"), PathBuf::from("/c")]
    );
}

#[test]
fn an_event_outside_or_above_the_watched_folders_affects_none() {
    let directories = watched(&["/a/b"]);

    assert!(affected(&[PathBuf::from("/elsewhere/x")], &directories).is_empty());
    assert!(affected(&[PathBuf::from("/a")], &directories).is_empty());
    assert!(affected(&[PathBuf::from("/a/bc")], &directories).is_empty());
    assert!(affected(&[], &HashSet::new()).is_empty());
}

#[test]
fn directory_watching_reacts_to_create_modify_remove_and_any_events_only() {
    assert!(is_change(&Event::new(EventKind::Any)));
    assert!(is_change(&Event::new(EventKind::Create(CreateKind::File))));
    assert!(is_change(&Event::new(EventKind::Modify(ModifyKind::Any))));
    assert!(is_change(&Event::new(EventKind::Remove(
        RemoveKind::Folder
    ))));
    assert!(!is_change(&Event::new(EventKind::Access(AccessKind::Read))));
    assert!(!is_change(&Event::new(EventKind::Other)));
}

#[test]
fn file_identity_keeps_a_watch_on_the_exact_folder() {
    let root = crate::backend::scratch::Scratch::new("watch-identity");
    let exact = root.join("Inside ");
    fs::create_dir(&exact).unwrap();
    fs::create_dir(root.join("Inside")).unwrap();
    assert_eq!(watchable(vec![path_string(&exact)]).unwrap(), vec![exact]);
}
