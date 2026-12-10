//! Items appear only when complete: each is written into its stage and put
//! in place whole, by the sequential and the parallel copy alike.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use super::{cancelled_at, item, plain, stages, tree_with_a_broken_link};
use crate::backend::scratch::Scratch;
use crate::copier::{copy_all, copy_parallel, move_all, stage_name, CopyItem, Symlinks};
use crate::error::{ErrorKind, Result};

/// A folder with files at two depths.
fn tree(src: &Path) {
    fs::create_dir_all(src.join("sub")).expect("nested src");
    for index in 0..20 {
        fs::write(src.join(format!("f{index}.txt")), format!("file {index}")).expect("write");
    }
    fs::write(src.join("sub/leaf.txt"), "leaf").expect("leaf");
}

fn named(from: &Path, to: &Path, stage: &str) -> CopyItem {
    CopyItem {
        stage: Some(stage.into()),
        placing: None,
        ..plain(from, to)
    }
}

/// Copies `copy` one way or the other, with `checkpoint`.
fn copy_with(
    parallel: bool,
    copy: &[CopyItem],
    checkpoint: impl Fn(Option<&Path>) -> Result<()> + Sync,
) -> Result<()> {
    if parallel {
        copy_parallel(copy, 4, |_| {}, checkpoint)
    } else {
        copy_all(copy, |_| {}, checkpoint)
    }
}

#[test]
fn a_copy_shows_at_its_destination_only_once_complete() {
    for parallel in [false, true] {
        for folder in [false, true] {
            let root = Scratch::new("staged-copy");
            let src = root.join("src");
            let dst = root.join("dst");
            if folder {
                tree(&src);
            } else {
                fs::write(&src, "x".repeat(100_000)).expect("source");
            }
            let checks = AtomicUsize::new(0);

            copy_with(
                parallel,
                &[named(&src, &dst, ".phyle-copy-1-0.tmp")],
                |_| {
                    assert!(!dst.exists(), "the destination showed half copied");
                    checks.fetch_add(1, Ordering::Relaxed);
                    Ok(())
                },
            )
            .expect("copied");

            assert!(checks.load(Ordering::Relaxed) > 1);
            if folder {
                assert_eq!(
                    fs::read_to_string(dst.join("sub/leaf.txt")).expect("leaf"),
                    "leaf"
                );
                assert_eq!(fs::read_dir(&dst).expect("list").count(), 21);
            } else {
                assert_eq!(fs::read(&dst).expect("file").len(), 100_000);
            }
            assert!(stages(&root).is_empty(), "a stage was left");
        }
    }
}

#[test]
fn a_job_item_is_written_into_its_named_stage() {
    let root = Scratch::new("named-stage");
    let src = root.join("src");
    tree(&src);
    let dst = root.join("dst");
    let name = stage_name("copy-18c-2", 4);
    assert_eq!(name, ".phyle-copy-18c-2-4.tmp");
    // One left by the job's earlier run is carried on in, without what the
    // source doesn't hold.
    fs::create_dir(root.join(&name)).expect("leftover stage");
    fs::write(root.join(&name).join("stale.txt"), "stale").expect("stale");
    let seen = Mutex::new(false);

    copy_all(
        &[named(&src, &dst, &name)],
        |_| {},
        |_| {
            if root.join(&name).join("f0.txt").exists() {
                *seen.lock().unwrap() = true;
            }
            Ok(())
        },
    )
    .expect("copied");

    assert!(
        *seen.lock().unwrap(),
        "the copy never went through the stage"
    );
    assert!(!dst.join("stale.txt").exists());
    assert!(!root.join(&name).exists());
}

#[test]
fn a_cancel_leaves_nothing_behind() {
    for parallel in [false, true] {
        for folder in [false, true] {
            let root = Scratch::new("staged-cancel");
            let src = root.join("src");
            let dst = root.join("dst");
            if folder {
                tree(&src);
            } else {
                fs::write(&src, "x".repeat(100_000)).expect("source");
            }
            let checks = AtomicUsize::new(0);

            let error = copy_with(
                parallel,
                &[named(&src, &dst, ".phyle-copy-1-0.tmp")],
                |_| {
                    if checks.fetch_add(1, Ordering::Relaxed) >= 3 {
                        Err(cancelled_at(&src))
                    } else {
                        Ok(())
                    }
                },
            )
            .expect_err("cancelled");

            assert_eq!(error.kind, ErrorKind::Cancelled);
            assert!(
                !dst.exists(),
                "parallel {parallel}, folder {folder}: a destination was left"
            );
            assert!(
                stages(&root).is_empty(),
                "parallel {parallel}, folder {folder}: a stage was left"
            );
        }
    }
}

#[test]
fn a_folder_whose_contents_partly_failed_is_placed_with_the_rest() {
    for parallel in [false, true] {
        let root = Scratch::new("staged-partial");
        let src = root.join("src");
        let dst = root.join("dst");
        tree_with_a_broken_link(&src);

        let error = copy_with(
            parallel,
            &[CopyItem {
                stage: Some(".phyle-copy-1-0.tmp".into()),
                placing: None,
                ..item(&src, &dst, false, Symlinks::Follow)
            }],
            |_| Ok(()),
        )
        .expect_err("the broken link fails");

        // The failure names where the item went, not its stage.
        let path = error.path.expect("a path");
        assert!(!path.contains(".phyle-"), "{path}");
        assert!(dst.join("a.txt").exists() && dst.join("sub/c.txt").exists());
        assert!(stages(&root).is_empty());
    }
}

#[test]
fn a_file_that_fails_is_thrown_away() {
    let root = Scratch::new("staged-failed-file");
    let src = root.join("link");
    std::os::unix::fs::symlink("/no/such/target-xyz", &src).expect("broken link");
    let dst = root.join("dst");

    copy_all(
        &[item(&src, &dst, false, Symlinks::Follow)],
        |_| {},
        |_| Ok(()),
    )
    .expect_err("the link's target is missing");

    assert!(!dst.exists());
    assert!(stages(&root).is_empty());
}

#[test]
fn a_destination_that_appears_meanwhile_is_kept_and_the_copy_refused() {
    for parallel in [false, true] {
        for folder in [false, true] {
            let root = Scratch::new("staged-late");
            let src = root.join("src");
            let dst = root.join("dst");
            if folder {
                tree(&src);
            } else {
                fs::write(&src, "copied").expect("source");
            }

            let error = copy_with(parallel, &[plain(&src, &dst)], |_| {
                if !dst.exists() && !stages(&root).is_empty() {
                    fs::write(&dst, "someone else's").expect("racing destination");
                }
                Ok(())
            })
            .expect_err("refused");

            assert_eq!(error.kind, ErrorKind::Exists);
            assert_eq!(fs::read_to_string(&dst).expect("kept"), "someone else's");
            assert!(stages(&root).is_empty());
        }
    }
}

#[test]
fn a_taken_name_is_refused_before_anything_copies() {
    let root = Scratch::new("staged-taken");
    let src = root.join("src");
    tree(&src);
    let dst = root.join("dst");
    fs::create_dir(&dst).expect("taken");

    let error = copy_all(
        &[plain(&src, &dst)],
        |_| {},
        |_| {
            assert!(stages(&root).is_empty(), "it copied before refusing");
            Ok(())
        },
    )
    .expect_err("refused");

    assert_eq!(error.kind, ErrorKind::Exists);
    assert!(stages(&root).is_empty());
}

#[test]
fn a_replacement_swaps_in_whole() {
    for parallel in [false, true] {
        let root = Scratch::new("staged-replace");
        let src = root.join("src");
        let dst = root.join("dst");
        fs::write(&src, "new".repeat(30_000)).expect("source");
        fs::write(&dst, "old").expect("destination");

        copy_with(
            parallel,
            &[item(&src, &dst, true, Symlinks::Preserve)],
            |_| {
                assert_eq!(fs::read_to_string(&dst).expect("still there"), "old");
                Ok(())
            },
        )
        .expect("replaced");

        assert_eq!(fs::read(&dst).expect("replaced").len(), 90_000);
        assert!(stages(&root).is_empty());
    }
}

#[test]
fn a_move_by_copy_uses_its_named_stage_and_shows_only_once_complete() {
    let root = Scratch::new("staged-move");
    let target = root.join("target");
    tree(&target);
    let link = root.join("link");
    std::os::unix::fs::symlink(&target, &link).expect("link");
    let dst = root.join("dst");
    let seen = Mutex::new(false);

    move_all(
        &[CopyItem {
            stage: Some(".phyle-move-1-0.tmp".into()),
            placing: None,
            ..item(&link, &dst, false, Symlinks::Follow)
        }],
        |_| {},
        |_| {
            assert!(!dst.exists());
            if root.join(".phyle-move-1-0.tmp").exists() {
                *seen.lock().unwrap() = true;
            }
            Ok(())
        },
    )
    .expect("moved");

    assert!(*seen.lock().unwrap());
    assert_eq!(
        fs::read_to_string(dst.join("sub/leaf.txt")).expect("leaf"),
        "leaf"
    );
    assert!(!link.exists());
    assert!(stages(&root).is_empty());
}

/// A folder's stage as a crash left it partway: some files whole, one cut
/// short, one the right size but not yet given its age, one the source no
/// longer holds, and a link half made.
fn left_partway(src: &Path, stage: &Path) {
    tree(src);
    fs::create_dir_all(stage.join("sub")).expect("stage");
    for index in 0..10 {
        let name = format!("f{index}.txt");
        fs::copy(src.join(&name), stage.join(&name)).expect("whole");
        let modified = fs::metadata(src.join(&name)).unwrap().modified().unwrap();
        fs::File::options()
            .write(true)
            .open(stage.join(&name))
            .unwrap()
            .set_times(fs::FileTimes::new().set_modified(modified))
            .unwrap();
    }
    fs::write(stage.join("f10.txt"), "fil").expect("cut short");
    fs::write(stage.join("f11.txt"), "XXXX XX").expect("not yet aged");
    fs::write(stage.join("gone.txt"), "gone").expect("gone from the source");
    std::os::unix::fs::symlink("f0.txt", src.join("link")).expect("link");
    std::os::unix::fs::symlink("elsewhere", stage.join("link")).expect("half-made link");
}

/// Every file under `folder`, with what it holds.
fn contents(folder: &Path) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(at) = pending.pop() {
        for entry in fs::read_dir(&at).unwrap().flatten() {
            let path = entry.path();
            let name = path
                .strip_prefix(folder)
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let kind = entry.file_type().unwrap();
            if kind.is_symlink() {
                found.push((
                    name,
                    format!("-> {}", fs::read_link(&path).unwrap().display()),
                ));
            } else if kind.is_dir() {
                pending.push(path);
            } else {
                found.push((name, fs::read_to_string(&path).unwrap()));
            }
        }
    }
    found.sort();
    found
}

#[test]
fn a_folder_carries_on_in_the_stage_an_earlier_run_left() {
    use std::os::unix::fs::MetadataExt;

    for parallel in [false, true] {
        let root = Scratch::new("left-stage");
        let (src, dst) = (root.join("src"), root.join("dst"));
        let name = stage_name("copy-7", 0);
        let stage = root.join(&name);
        left_partway(&src, &stage);
        let whole = fs::metadata(stage.join("f3.txt")).unwrap().ino();
        let progress = Mutex::new(Vec::new());

        let item = [named(&src, &dst, &name)];
        let report = |progress_now: crate::model::Progress| {
            progress.lock().unwrap().push(progress_now.processed_bytes);
        };
        if parallel {
            copy_parallel(&item, 4, report, |_| Ok(())).expect("copied");
        } else {
            copy_all(&item, report, |_| Ok(())).expect("copied");
        }

        assert_eq!(contents(&dst), contents(&src), "parallel {parallel}");
        assert_eq!(
            fs::metadata(dst.join("f3.txt")).unwrap().ino(),
            whole,
            "a whole file is kept, parallel {parallel}"
        );
        assert!(!stage.exists());
        let total: u64 = (0..20)
            .map(|index| format!("file {index}").len() as u64)
            .sum::<u64>()
            + 4;
        assert_eq!(
            progress.lock().unwrap().last().copied(),
            Some(total),
            "kept files count as copied, parallel {parallel}"
        );
    }
}

#[test]
fn a_files_stage_left_is_started_over() {
    let root = Scratch::new("left-file-stage");
    let (src, dst) = (root.join("a.txt"), root.join("b.txt"));
    fs::write(&src, "whole file").unwrap();
    let name = stage_name("copy-7", 0);
    fs::write(root.join(&name), "whole").unwrap();

    copy_all(&[named(&src, &dst, &name)], |_| {}, |_| Ok(())).expect("copied");

    assert_eq!(fs::read_to_string(&dst).unwrap(), "whole file");
    assert!(!root.join(&name).exists());
}

#[test]
fn a_folder_moved_across_disks_carries_on_in_its_left_stage() {
    // Within one disk a move is a rename; the stage is used only by a move
    // that copies, which a followed link to a folder does here.
    let root = Scratch::new("left-move-stage");
    let (real, src, dst) = (root.join("real"), root.join("src"), root.join("dst"));
    let name = stage_name("move-7", 0);
    left_partway(&real, &root.join(&name));
    // Followed, the link inside would copy as a file.
    fs::remove_file(real.join("link")).unwrap();
    std::os::unix::fs::symlink(&real, &src).unwrap();
    let wanted = contents(&real);

    move_all(
        &[CopyItem {
            symlinks: Symlinks::Follow,
            ..named(&src, &dst, &name)
        }],
        |_| {},
        |_| Ok(()),
    )
    .expect("moved");

    assert_eq!(contents(&dst), wanted);
    assert!(!root.join(&name).exists());
}
