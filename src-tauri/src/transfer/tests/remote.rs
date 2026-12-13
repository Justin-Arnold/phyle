use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{before, remote, upload_task};
use crate::backend::scratch::Scratch;
use crate::error::{Error, ErrorKind};
use crate::jobs::{JobCtx, Jobs};
use crate::model::ItemStatus;
use crate::transfer::affected::{remote_delete_affected, Before, Shape, Snapshot};
use crate::transfer::remote_runner::{run_remote_items, RemoteItem, Route};
use crate::transfer::Op;

use super::fs_remotes;

#[test]
fn a_failed_remote_to_remote_item_always_counts_as_affected() {
    let task = RemoteItem {
        index: 0,
        route: Route::Across {
            from: remote("remote://left/Folder"),
            to: remote("remote://right/Folder"),
        },
        overwrite: false,
        from: "remote://left/Folder".to_string(),
        to: "remote://right/Folder".to_string(),
        label: "Folder".to_string(),
    };
    let error = Error::new(
        ErrorKind::RemoteStatFailed,
        "A descendant could not be read.",
    )
    .at("remote://left/Folder/child");

    assert!(task.affected(&error, Op::Copy, &Before::default()));
}

#[test]
fn remote_tasks_run_together_and_carry_on_past_failures() {
    let base = Scratch::new("remote-continue");
    let src = base.join("src");
    let remote_root = base.join("remote");
    fs::create_dir_all(&src).expect("src dir");
    fs::create_dir_all(&remote_root).expect("remote dir");

    let mut tasks = Vec::new();
    for index in 0..6 {
        let file = src.join(format!("f{index}.txt"));
        fs::write(&file, format!("content-{index}")).expect("write source");
        tasks.push(upload_task(
            index,
            file,
            &format!("remote://test/f{index}.txt"),
            &format!("f{index}"),
        ));
    }
    // A missing source in the middle must not stop the healthy items.
    tasks.push(upload_task(
        6,
        src.join("missing.txt"),
        "remote://test/missing.txt",
        "missing",
    ));

    let remotes = fs_remotes(&remote_root);
    let job = JobCtx::detached(Jobs::default(), None);
    let processed = AtomicU64::new(0);
    let progress_calls = AtomicU64::new(0);

    let (results, cancelled) = tauri::async_runtime::block_on(run_remote_items(
        &remotes,
        &job,
        Op::Copy,
        tasks,
        4,
        &processed,
        7,
        |_done, _total, _label| {
            progress_calls.fetch_add(1, Ordering::Relaxed);
        },
    ));

    assert!(!cancelled);
    assert_eq!(results.len(), 7);
    assert!(results[..6]
        .iter()
        .all(|result| result.status == ItemStatus::Completed));
    assert_eq!(results[6].status, ItemStatus::Failed);
    assert_eq!(results[6].index, 6);

    for index in 0..6 {
        assert!(
            remote_root.join(format!("f{index}.txt")).is_file(),
            "f{index} should have been copied despite the failing item"
        );
    }
    assert_eq!(processed.load(Ordering::Relaxed), 6);
    assert_eq!(progress_calls.load(Ordering::Relaxed), 6);
    assert!(!remote_root.join("missing.txt").exists());
}

#[test]
fn remote_tasks_report_each_failure() {
    let base = Scratch::new("remote-aggregate");
    let src = base.join("src");
    let remote_root = base.join("remote");
    fs::create_dir_all(&src).expect("src dir");
    fs::create_dir_all(&remote_root).expect("remote dir");

    let good = src.join("good.txt");
    fs::write(&good, "good").expect("write good");

    let tasks = vec![
        upload_task(0, src.join("missing-a.txt"), "remote://test/a.txt", "a"),
        upload_task(1, good, "remote://test/good.txt", "good"),
        upload_task(2, src.join("missing-b.txt"), "remote://test/b.txt", "b"),
    ];

    let remotes = fs_remotes(&remote_root);
    let job = JobCtx::detached(Jobs::default(), None);
    let processed = AtomicU64::new(0);

    let (results, cancelled) = tauri::async_runtime::block_on(run_remote_items(
        &remotes,
        &job,
        Op::Copy,
        tasks,
        4,
        &processed,
        3,
        |_d, _t, _l| {},
    ));

    assert!(!cancelled);
    assert_eq!(results[0].status, ItemStatus::Failed);
    assert_eq!(results[1].status, ItemStatus::Completed);
    assert_eq!(results[2].status, ItemStatus::Failed);
    assert!(remote_root.join("good.txt").is_file());
}

#[test]
fn remote_tasks_do_not_start_once_cancelled() {
    let base = Scratch::new("remote-cancel");
    let src = base.join("src");
    let remote_root = base.join("remote");
    fs::create_dir_all(&src).expect("src dir");
    fs::create_dir_all(&remote_root).expect("remote dir");
    let file = src.join("f.txt");
    fs::write(&file, "data").expect("write source");

    let tasks = vec![upload_task(0, file, "remote://test/f.txt", "f")];
    let remotes = fs_remotes(&remote_root);
    let jobs = Jobs::default();
    jobs.cancel("job-1");
    let job = JobCtx::detached(jobs, Some("job-1".to_string()));
    let processed = AtomicU64::new(0);

    let (results, cancelled) = tauri::async_runtime::block_on(run_remote_items(
        &remotes,
        &job,
        Op::Copy,
        tasks,
        4,
        &processed,
        1,
        |_d, _t, _l| {},
    ));

    assert!(cancelled);
    assert_eq!(results[0].status, ItemStatus::NotStarted);
    assert_eq!(processed.load(Ordering::Relaxed), 0);
}

#[test]
fn a_remote_delete_error_affected_items_unless_the_first_stat_failed() {
    let error = |kind: ErrorKind| Error::new(kind, "x");

    assert!(!remote_delete_affected(&error(ErrorKind::RemoteStatFailed)));
    assert!(remote_delete_affected(&error(
        ErrorKind::RemoteDeleteFailed
    )));
    assert!(remote_delete_affected(&error(ErrorKind::Cancelled)));
    assert!(remote_delete_affected(&error(ErrorKind::Io)));
}

fn download_task(to: PathBuf) -> RemoteItem {
    RemoteItem {
        index: 0,
        route: Route::Down {
            from: remote("remote://vol/file"),
            to: to.clone(),
        },
        overwrite: false,
        from: "remote://vol/file".to_string(),
        to: Scratch::text(&to),
        label: Scratch::text(&to),
    }
}

#[test]
fn a_remote_download_error_is_clean_only_when_the_local_side_is_unchanged() {
    let root = Scratch::new("download-affected");
    let target = root.join("file");
    let task = download_task(target.clone());
    let error = |kind: ErrorKind| Error::new(kind, "x");
    let nothing = Before::default();

    assert!(!task.affected(&error(ErrorKind::Io), Op::Copy, &nothing));
    assert!(
        task.affected(&error(ErrorKind::RemoteDeleteFailed), Op::Move, &nothing),
        "a move that failed deleting the remote source is always affected"
    );
    assert!(!task.affected(&error(ErrorKind::RemoteDeleteFailed), Op::Copy, &nothing));

    fs::write(&target, "existing").expect("write target");
    let existing = before(&None, &Snapshot::take(&Scratch::text(&target)));
    for kind in [
        ErrorKind::RemoteStatFailed,
        ErrorKind::Exists,
        ErrorKind::TypeConflict,
    ] {
        assert!(!task.affected(&error(kind), Op::Copy, &existing), "{kind}");
    }
    assert!(task.affected(&error(ErrorKind::Io), Op::Copy, &existing));

    fs::write(&target, "changed contents").expect("change target");
    assert!(task.affected(&error(ErrorKind::Exists), Op::Copy, &existing));
}

#[test]
fn an_upload_error_is_clean_only_when_the_source_was_already_missing() {
    let task = upload_task(0, PathBuf::from("/x"), "remote://vol/x", "x");
    let error = Error::new(ErrorKind::Io, "x");
    let snapshot = Some(Snapshot {
        shape: Shape::Plain,
        len: 1,
        mtime_ns: None,
        device: 1,
        inode: 1,
    });

    assert!(!task.affected(&error, Op::Copy, &Before::default()));
    assert!(task.affected(&error, Op::Copy, &before(&snapshot, &None)));
}

#[test]
fn a_remote_is_one_device_of_its_own() {
    use crate::remote::{RemoteConfig, Remotes};
    use crate::transfer::same_device;

    let base = Scratch::new("remote-device");
    let remotes = Remotes::default();
    for id in ["left", "right"] {
        fs::create_dir_all(base.join(id)).expect("remote folder");
        remotes
            .register(RemoteConfig {
                id: id.to_string(),
                name: id.to_string(),
                scheme: "fs".to_string(),
                root: Some(Scratch::text(&base.join(id))),
                options: Default::default(),
            })
            .expect("register");
    }
    let same = |paths: &[&str], into: &str| {
        let paths = paths.iter().map(|path| path.to_string()).collect();
        tauri::async_runtime::block_on(same_device(&remotes, paths, into.to_string()))
            .expect("compare devices")
    };

    assert!(same(&["remote://left/a.txt"], "remote://left/sub"));
    assert!(same(&["remote://left/sub/a.txt"], "remote://left"));
    assert!(!same(&["remote://left/a.txt"], "remote://right"));
    assert!(!same(
        &["remote://left/a.txt", "remote://right/b.txt"],
        "remote://left/sub"
    ));
    assert!(!same(&["remote://left/a.txt"], &Scratch::text(&base)));
    assert!(!same(
        &[&Scratch::text(&base.join("a.txt"))],
        "remote://left"
    ));
}
