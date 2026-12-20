//! Tests for tracking downloaded copies and noticing their changes.

use super::*;
use crate::paths;
use notify::event::{AccessKind, CreateKind, ModifyKind, RemoveKind};

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("phyle-tools-{label}-{}", paths::nonce(10)));
    std::fs::create_dir_all(&root).expect("create temp root");
    root
}

fn target(local_path: &Path) -> Target {
    Target {
        copy: local_path.to_path_buf(),
        remote: RemoteRef {
            remote: "nas".to_string(),
            inner: "docs/file.txt".to_string(),
        },
    }
}

fn clean(local_path: &Path, ends_at: Instant) -> Tracked {
    Tracked {
        target: target(local_path),
        seen: None,
        synced: None,
        failed: None,
        last_attempt: None,
        retry_at: None,
        changed_at: None,
        ends_at,
    }
}

fn tracking(paths: &[&Path]) -> Tracker {
    let ends_at = Instant::now() + Duration::from_secs(3600);
    Tracker {
        by_path: paths
            .iter()
            .map(|path| (path.to_path_buf(), clean(path, ends_at)))
            .collect(),
        folders: HashSet::new(),
    }
}

fn changed(tracker: &Tracker) -> Vec<PathBuf> {
    let mut changed = tracker
        .by_path
        .iter()
        .filter(|(_, tracked)| tracked.changed_at.is_some())
        .map(|(path, _)| path.clone())
        .collect::<Vec<_>>();
    changed.sort();
    changed
}

#[test]
fn local_file_signatures_exist_only_for_regular_files() {
    let root = temp_root("signature");
    let file = root.join("a.txt");
    std::fs::write(&file, b"hello").expect("write file");

    let stamp = Stamp::of(&file).expect("file stamp");
    assert_eq!(stamp.bytes, 5);
    assert!(stamp.secs > 0);
    assert_eq!(Stamp::of(&root), None);
    assert_eq!(Stamp::of(&root.join("missing.txt")), None);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn adding_remote_edit_watches_records_the_current_signature_and_parent_folder() {
    let root = temp_root("add-watch");
    let file = root.join("a.txt");
    std::fs::write(&file, b"hello").expect("write file");
    let missing = root.join("missing").join("b.txt");
    let mut tracker = Tracker::default();
    let before = Instant::now();

    tracker.add(baseline(vec![target(&file), target(&missing)]), None);

    assert_eq!(
        tracker.by_path.keys().cloned().collect::<Vec<_>>(),
        vec![file.clone()]
    );
    assert_eq!(tracker.folders, HashSet::from([root.clone()]));
    let tracked = &tracker.by_path[&file];
    let stamp = Stamp::of(&file);
    assert!(stamp.is_some());
    assert_eq!(tracked.seen, stamp);
    assert_eq!(tracked.synced, stamp);
    assert_eq!(tracked.failed, None);
    assert!(tracked.last_attempt.is_none());
    assert!(tracked.retry_at.is_none());
    assert!(tracked.changed_at.is_none());
    assert!(tracked.ends_at >= before + LIFETIME);
    assert_eq!(LIFETIME, Duration::from_secs(12 * 60 * 60));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_event_on_a_watched_file_marks_only_that_file_dirty() {
    let first = Path::new("/tmp/edit/a.txt");
    let second = Path::new("/tmp/edit/b.txt");
    let mut tracker = tracking(&[first, second]);
    tracker.by_path.get_mut(first).expect("first copy").retry_at =
        Some(Instant::now() + Duration::from_secs(30));

    tracker.touch(&[first.to_path_buf()]);

    assert_eq!(changed(&tracker), vec![first.to_path_buf()]);
    assert!(tracker.by_path[first].retry_at.is_none());
}

#[test]
fn an_event_on_a_folder_marks_every_watch_inside_it_dirty() {
    let first = Path::new("/tmp/edit/a.txt");
    let second = Path::new("/tmp/edit/b.txt");
    let mut tracker = tracking(&[first, second]);

    tracker.touch(&[PathBuf::from("/tmp/edit")]);

    assert_eq!(
        changed(&tracker),
        vec![first.to_path_buf(), second.to_path_buf()]
    );
}

#[test]
fn an_event_below_a_watched_path_marks_it_dirty_but_a_sibling_name_does_not() {
    let first = Path::new("/tmp/edit/a.txt");
    let second = Path::new("/tmp/edit/b.txt");
    let mut tracker = tracking(&[first, second]);

    tracker.touch(&[
        PathBuf::from("/tmp/edit/a.txt/inner"),
        PathBuf::from("/tmp/edit/b.txt.swp"),
        PathBuf::from("/elsewhere/b.txt"),
    ]);

    assert_eq!(changed(&tracker), vec![first.to_path_buf()]);
}

#[test]
fn scanning_all_remote_edit_watches_marks_every_one_dirty() {
    let first = Path::new("/tmp/edit/a.txt");
    let second = Path::new("/srv/other/b.txt");
    let mut tracker = tracking(&[first, second]);

    tracker.apply(Command::AllChanged, None);

    assert_eq!(
        changed(&tracker),
        vec![second.to_path_buf(), first.to_path_buf()]
    );
    assert!(tracker.folders.is_empty());
}

#[test]
fn remote_edit_commands_dispatch_to_the_matching_helper() {
    let root = temp_root("dispatch");
    let file = root.join("a.txt");
    std::fs::write(&file, b"hello").expect("write file");
    let mut tracker = Tracker::default();

    tracker.apply(Command::Watch(baseline(vec![target(&file)])), None);
    assert!(tracker.by_path.contains_key(&file));
    assert!(changed(&tracker).is_empty());

    tracker.apply(Command::Changed(vec![file.clone()]), None);
    assert_eq!(changed(&tracker), vec![file.clone()]);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_fallback_scan_marks_only_watches_whose_file_changed() {
    let root = temp_root("fallback-scan");
    let unchanged = root.join("unchanged.txt");
    let edited = root.join("changed.txt");
    let missing = root.join("missing.txt");
    std::fs::write(&unchanged, b"same").expect("write unchanged");
    std::fs::write(&edited, b"new contents").expect("write changed");
    let stale = Stamp {
        bytes: 1,
        secs: 1,
        nanos: 0,
    };
    let mut tracker = tracking(&[&unchanged, &edited, &missing]);
    tracker.by_path.get_mut(&unchanged).expect("unchanged").seen = Stamp::of(&unchanged);
    tracker.by_path.get_mut(&edited).expect("changed").seen = Some(stale);
    tracker.by_path.get_mut(&missing).expect("missing").seen = Some(stale);
    let now = Instant::now();

    tracker.rescan(now);

    assert_eq!(changed(&tracker), vec![edited.clone()]);
    assert_eq!(tracker.by_path[&edited].changed_at, Some(now));
    assert_eq!(tracker.by_path[&edited].seen, Stamp::of(&edited));
    assert_eq!(tracker.by_path[&unchanged].seen, Stamp::of(&unchanged));
    assert_eq!(tracker.by_path[&missing].seen, None);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn pruning_drops_expired_remote_edit_watches_and_their_folders() {
    let now = Instant::now();
    let kept = Path::new("/tmp/kept/a.txt");
    let expired = Path::new("/tmp/expired/b.txt");
    let mut tracker = Tracker {
        by_path: HashMap::from([
            (
                kept.to_path_buf(),
                clean(kept, now + Duration::from_secs(1)),
            ),
            (expired.to_path_buf(), clean(expired, now)),
        ]),
        folders: HashSet::from([
            PathBuf::from("/tmp/kept"),
            PathBuf::from("/tmp/expired"),
            PathBuf::from("/tmp/unrelated"),
        ]),
    };

    tracker.prune(None, now);

    assert_eq!(
        tracker.by_path.keys().cloned().collect::<Vec<_>>(),
        vec![kept.to_path_buf()]
    );
    assert_eq!(tracker.folders, HashSet::from([PathBuf::from("/tmp/kept")]));
}

#[test]
fn a_copy_is_due_once_changed_settled_and_past_any_retry_wait() {
    let now = Instant::now();
    let mut tracked = clean(Path::new("/tmp/a.txt"), now + LIFETIME);
    assert!(!tracked.is_due(now), "nothing changed");

    tracked.changed_at = Some(now);
    assert!(!tracked.is_due(now), "not settled yet");
    assert!(tracked.is_due(now + SETTLE));

    tracked.retry_at = Some(now + RETRY);
    assert!(!tracked.is_due(now + SETTLE), "waiting to retry");
    assert!(tracked.is_due(now + RETRY));
}

#[test]
fn remote_edit_sync_ignores_only_access_events() {
    assert!(!is_change(&Event::new(EventKind::Access(AccessKind::Read))));
    assert!(is_change(&Event::new(EventKind::Create(CreateKind::File))));
    assert!(is_change(&Event::new(EventKind::Modify(ModifyKind::Any))));
    assert!(is_change(&Event::new(EventKind::Remove(RemoveKind::File))));
    assert!(is_change(&Event::new(EventKind::Any)));
    assert!(is_change(&Event::new(EventKind::Other)));
}

#[test]
fn the_remote_edit_path_is_the_remote_uri_of_the_target() {
    let mut target = target(Path::new("/tmp/local.txt"));
    assert_eq!(target.remote_uri(), "remote://nas/docs/file.txt");

    target.remote.inner = String::new();
    assert_eq!(target.remote_uri(), "remote://nas/");
}

#[test]
fn an_ended_watch_removes_its_copy_unless_it_holds_changes_not_uploaded() {
    let copy_in = |name: &str| {
        let copy = opened::new_folder(opened::Kind::Remote, Some(1))
            .unwrap()
            .join(name);
        std::fs::write(&copy, "x").unwrap();
        copy
    };
    let synced = copy_in("synced.txt");
    let unsent = copy_in("unsent.txt");
    let forgotten = copy_in("forgotten.txt");
    let now = Instant::now();
    let watch = |copy: &Path, ends_at: Instant, remote: &str| {
        let mut tracked = clean(copy, ends_at);
        tracked.synced = Stamp::of(copy);
        tracked.target.remote.remote = remote.to_string();
        (copy.to_path_buf(), tracked)
    };
    let mut tracker = Tracker {
        by_path: HashMap::from([
            watch(&synced, now, "nas"),
            watch(&unsent, now, "nas"),
            watch(&forgotten, now + Duration::from_secs(60), "gone"),
        ]),
        folders: HashSet::new(),
    };
    std::fs::write(&unsent, "changed and not uploaded").unwrap();

    tracker.prune(None, now);
    assert!(!synced.parent().unwrap().exists());
    assert!(unsent.exists(), "its changes are kept");
    assert!(forgotten.exists(), "still watched");

    tracker.apply(Command::Forget("gone".to_string()), None);
    assert!(!forgotten.parent().unwrap().exists());
    assert!(tracker.by_path.is_empty());

    opened::discard(&unsent);
}

#[test]
fn short_command_edit_before_watcher_starts_is_seen() {
    let root = crate::backend::scratch::Scratch::new("fast-edit");
    let file = root.join("file.txt");
    std::fs::write(&file, b"before").unwrap();
    let command = Command::Watch(baseline(vec![target(&file)]));
    std::fs::write(&file, b"after").unwrap();
    let mut tracker = Tracker::default();
    tracker.apply(command, None);
    tracker.rescan(Instant::now());
    assert_eq!(changed(&tracker), vec![file]);
}
