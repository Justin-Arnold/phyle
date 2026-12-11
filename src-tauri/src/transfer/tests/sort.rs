use std::path::{Path, PathBuf};

use super::{assert_archive_read_only, transfer, ARCHIVE_ITEM};
use crate::copier::Symlinks;
use crate::paths;
use crate::transfer::copy_move::{sort, Sorted};
use crate::transfer::remote_runner::Route;
use crate::transfer::Op;

fn copy(items: Vec<crate::transfer::BatchItem>) -> Sorted {
    sort(Op::Copy, items)
}

#[test]
fn copy_sends_plain_paths_to_local_work_in_input_order() {
    let sorted = copy(vec![
        transfer("/a", "/to/a"),
        transfer("remote://vol/x", "remote://vol/y"),
        transfer("relative", "~/b"),
    ]);

    let local = sorted
        .local
        .iter()
        .map(|queued| {
            (
                queued.index,
                queued.item.from.as_str(),
                queued.item.to.as_str(),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(local, vec![(0, "/a", "/to/a"), (2, "relative", "~/b")]);
    assert_eq!(sorted.remote.len(), 1);
    assert!(sorted.archived.is_empty());
    assert!(sorted.refused.is_empty());
}

#[test]
fn copy_between_remotes_is_a_remote_to_remote_task_labelled_with_the_target() {
    let mut item = transfer("remote://left/Folder", "remote://right//Folder/");
    item.overwrite = true;

    let sorted = copy(vec![item]);

    let task = &sorted.remote[0];
    assert_eq!(task.index, 0);
    assert!(task.overwrite);
    assert_eq!(task.from, "remote://left/Folder");
    assert_eq!(task.to, "remote://right//Folder/");
    assert_eq!(task.label, "remote://right/Folder");
    match &task.route {
        Route::Across { from, to } => {
            assert_eq!(from.remote, "left");
            assert_eq!(from.inner, "Folder");
            assert_eq!(to.remote, "right");
            assert_eq!(to.inner, "Folder");
        }
        _ => panic!("expected a remote-to-remote task"),
    }
}

#[test]
fn copy_from_a_remote_to_a_local_path_expands_the_target_and_labels_it_as_typed() {
    let home = paths::home().expect("home folder");

    let sorted = copy(vec![transfer("remote://vol/report.pdf", "~/report.pdf")]);

    let task = &sorted.remote[0];
    assert_eq!(task.to, "~/report.pdf");
    assert_eq!(task.label, "~/report.pdf");
    match &task.route {
        Route::Down { from, to } => {
            assert_eq!(from.remote, "vol");
            assert_eq!(from.inner, "report.pdf");
            assert_eq!(to, &home.join("report.pdf"));
        }
        _ => panic!("expected a remote-to-local task"),
    }
    assert!(sorted.local.is_empty());
}

#[test]
fn copy_from_a_local_path_to_a_remote_keeps_the_symlink_mode() {
    let mut item = transfer(" /srv/photo.jpg ", "remote://vol");
    item.symlink_mode = Symlinks::Follow;

    let sorted = copy(vec![item]);

    let task = &sorted.remote[0];
    assert_eq!(task.from, " /srv/photo.jpg ");
    assert_eq!(task.label, "remote://vol/");
    match &task.route {
        Route::Up { from, to, symlinks } => {
            assert_eq!(from, &PathBuf::from("/srv/photo.jpg"));
            assert_eq!(to.remote, "vol");
            assert_eq!(to.inner, "");
            assert!(matches!(symlinks, Symlinks::Follow));
        }
        _ => panic!("expected a local-to-remote task"),
    }
}

#[test]
fn copy_out_of_an_archive_to_a_local_path_is_archive_work() {
    let sorted = copy(vec![
        transfer("/plain", "/to/plain"),
        transfer(ARCHIVE_ITEM, "/to/readme.txt"),
    ]);

    assert_eq!(sorted.archived.len(), 1);
    let (queued, archive_path) = &sorted.archived[0];
    assert_eq!(queued.index, 1);
    assert_eq!(queued.item.to, "/to/readme.txt");
    assert_eq!(archive_path.file(), Path::new("/srv/pack.zip"));
    assert_eq!(archive_path.inner(), "docs/readme.txt");
    assert_eq!(sorted.local.len(), 1);
    assert!(sorted.refused.is_empty());
}

#[test]
fn copy_into_an_archive_fails_as_read_only_but_out_of_one_to_a_remote_runs() {
    let sorted = copy(vec![
        transfer("/plain", ARCHIVE_ITEM),
        transfer(ARCHIVE_ITEM, "remote://vol/readme.txt"),
        transfer(ARCHIVE_ITEM, "archive:///srv/other.zip!/x"),
        transfer("remote://vol/x", ARCHIVE_ITEM),
    ]);

    assert_eq!(sorted.refused.len(), 3);
    assert_archive_read_only(&sorted.refused[0], 0, ARCHIVE_ITEM);
    assert_archive_read_only(&sorted.refused[1], 2, ARCHIVE_ITEM);
    assert_archive_read_only(&sorted.refused[2], 3, ARCHIVE_ITEM);
    assert_eq!(sorted.archived_up.len(), 1);
    let (queued, source, target) = &sorted.archived_up[0];
    assert_eq!(queued.index, 1);
    assert_eq!(source.inner(), "docs/readme.txt");
    assert_eq!(
        (target.remote.as_str(), target.inner.as_str()),
        ("vol", "readme.txt")
    );
    assert!(sorted.archived.is_empty());
    assert!(sorted.remote.is_empty());
    assert!(sorted.local.is_empty());
}

#[test]
fn copy_treats_malformed_archive_and_remote_uris_as_local_paths() {
    let sorted = copy(vec![
        transfer("archive:///srv/pack.zip", "/to/a"),
        transfer("remote:///x", "/to/b"),
        transfer("/from", "remote://"),
    ]);

    assert_eq!(sorted.local.len(), 3);
    assert!(sorted.archived.is_empty());
    assert!(sorted.remote.is_empty());
    assert!(sorted.refused.is_empty());
}

#[test]
fn move_rejects_any_archive_path_including_moves_out_of_an_archive() {
    let sorted = sort(
        Op::Move,
        vec![
            transfer(ARCHIVE_ITEM, "/to/readme.txt"),
            transfer("/plain", ARCHIVE_ITEM),
            transfer("remote://vol/x", ARCHIVE_ITEM),
            transfer("/plain", "/to/plain"),
        ],
    );

    assert_eq!(sorted.refused.len(), 3);
    assert_archive_read_only(&sorted.refused[0], 0, ARCHIVE_ITEM);
    assert_archive_read_only(&sorted.refused[1], 1, ARCHIVE_ITEM);
    assert_archive_read_only(&sorted.refused[2], 2, ARCHIVE_ITEM);
    assert_eq!(sorted.refused[0].to.as_deref(), Some("/to/readme.txt"));
    assert!(sorted.remote.is_empty());
    assert!(sorted.archived.is_empty());
    assert_eq!(sorted.local.len(), 1);
    assert_eq!(sorted.local[0].index, 3);
}

#[test]
fn move_sorts_remote_items_the_same_way_as_copy() {
    let home = paths::home().expect("home folder");
    let mut upload = transfer("~/up.txt", "remote://vol/dir/");
    upload.overwrite = true;

    let sorted = sort(
        Op::Move,
        vec![
            transfer("remote://a/x", "remote://b/y"),
            transfer("remote://a/z", "/to/z"),
            upload,
            transfer("/l", "/m"),
        ],
    );

    assert!(sorted.refused.is_empty());
    assert_eq!(sorted.local.len(), 1);
    assert_eq!(sorted.local[0].index, 3);
    assert_eq!(sorted.remote.len(), 3);

    assert!(matches!(sorted.remote[0].route, Route::Across { .. }));
    assert_eq!(sorted.remote[0].label, "remote://b/y");

    match &sorted.remote[1].route {
        Route::Down { to, .. } => assert_eq!(to, &PathBuf::from("/to/z")),
        _ => panic!("expected a remote-to-local task"),
    }
    assert_eq!(sorted.remote[1].label, "/to/z");

    assert!(sorted.remote[2].overwrite);
    assert_eq!(sorted.remote[2].label, "remote://vol/dir");
    match &sorted.remote[2].route {
        Route::Up { from, .. } => assert_eq!(from, &home.join("up.txt")),
        _ => panic!("expected a local-to-remote task"),
    }
    assert_eq!(
        sorted
            .remote
            .iter()
            .map(|task| task.index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
}
