use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::*;
use crate::backend::scratch::Scratch;
use crate::provider::dal::Dal;
use crate::remote::RemoteConfig;

mod cancel;
mod staged;

/// A provider over the local folder `root`, as the remote `test`.
fn folder_remote(root: &Path) -> Dal {
    Dal::open(&RemoteConfig {
        id: "test".to_string(),
        name: "Test".to_string(),
        scheme: "fs".to_string(),
        root: Some(root.to_string_lossy().into_owned()),
        options: HashMap::new(),
    })
    .expect("open the folder remote")
}

fn at(inner: &str) -> RemoteRef {
    RemoteRef {
        remote: "test".to_string(),
        inner: inner.to_string(),
    }
}

/// The `.phyle-…` items left in `folder`.
fn leftovers(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .expect("read the folder")
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(".phyle-"))
        .map(|entry| entry.path())
        .collect()
}

fn assert_untouched(folder: &Path, destination: &Path) {
    assert_eq!(
        fs::read(destination).expect("read the destination"),
        b"original"
    );
    assert!(leftovers(folder).is_empty(), "a stage file was left behind");
}

fn injected(point: Point) -> impl FnMut(Point) -> Result<()> {
    move |observed| {
        if observed == point {
            Err(Error::new(
                ErrorKind::RemoteFailed,
                "Injected write failure.",
            ))
        } else {
            Ok(())
        }
    }
}

#[test]
fn a_replacing_upload_stopped_at_any_point_leaves_the_old_file() {
    for point in [Point::Write, Point::Close, Point::Commit] {
        let remote_root = Scratch::new("stage-up");
        let local_root = Scratch::new("stage-up-src");
        let source = local_root.join("source.txt");
        let destination = remote_root.join("destination.txt");
        fs::write(&source, b"replacement").unwrap();
        fs::write(&destination, b"original").unwrap();
        let remote = folder_remote(&remote_root);

        let error = tauri::async_runtime::block_on(copy_file_up_with(
            &remote,
            &source,
            &at("destination.txt"),
            true,
            &mut FileRun::new(&TransferControl::default(), "source".to_string()),
            injected(point),
        ))
        .expect_err("the injected failure stops the upload");

        assert_eq!(error.kind, ErrorKind::RemoteFailed);
        assert_untouched(&remote_root, &destination);
    }
}

#[test]
fn a_replacing_copy_between_remotes_stopped_at_any_point_leaves_the_old_file() {
    for point in [Point::Write, Point::Close, Point::Commit] {
        let source_root = Scratch::new("stage-across-src");
        let target_root = Scratch::new("stage-across");
        fs::write(source_root.join("source.txt"), b"replacement").unwrap();
        let destination = target_root.join("destination.txt");
        fs::write(&destination, b"original").unwrap();
        let source = folder_remote(&source_root);
        let target = folder_remote(&target_root);

        let error = tauri::async_runtime::block_on(copy_file_across_with(
            &source,
            &target,
            &at("source.txt"),
            "source.txt",
            &at("destination.txt"),
            true,
            &mut FileRun::new(&TransferControl::default(), "source".to_string()),
            injected(point),
        ))
        .expect_err("the injected failure stops the copy");

        assert_eq!(error.kind, ErrorKind::RemoteFailed);
        assert_untouched(&target_root, &destination);
    }
}

#[test]
fn a_new_file_never_replaces_one_that_appeared_first() {
    let root = Scratch::new("late");
    let destination = root.join("destination.txt");
    fs::write(&destination, b"contender").unwrap();
    let remote = folder_remote(&root);

    let error = tauri::async_runtime::block_on(async {
        let mut staged = stage::open(&remote, "destination.txt", false, None).await?;
        if let Err(error) = staged.write(&remote, Bytes::from_static(b"late")).await {
            staged.abort(&remote).await;
            return Err(error);
        }
        staged.finish(&remote, 4, &mut |_| Ok(())).await
    })
    .expect_err("the late destination is kept");

    assert_eq!(error.kind, ErrorKind::Exists);
    assert_eq!(error.path.as_deref(), Some("remote://test/destination.txt"));
    assert_eq!(fs::read(&destination).unwrap(), b"contender");
    assert!(leftovers(&root).is_empty());
}

#[test]
fn a_replace_without_a_service_rename_is_refused_before_writing() {
    // The probing stage loop only runs without exclusive create, which the
    // folder service always has; this checks the refusal ahead of it.
    struct NoRename(Dal);

    #[async_trait::async_trait]
    impl Provider for NoRename {
        fn uri(&self, inner: &str) -> String {
            self.0.uri(inner)
        }
        fn caps(&self) -> crate::provider::Caps {
            crate::provider::Caps {
                rename: false,
                copy: true,
                ..self.0.caps()
            }
        }
        async fn list(&self, inner: &str) -> Result<crate::provider::Listing<'_>> {
            self.0.list(inner).await
        }
        async fn details(&self, inner: &str) -> Result<crate::model::EntryDetails> {
            self.0.details(inner).await
        }
        async fn create_folder(&self, inner: &str) -> Result<()> {
            self.0.create_folder(inner).await
        }
        async fn create_file(&self, inner: &str) -> Result<()> {
            self.0.create_file(inner).await
        }
        async fn rename(&self, from: &str, to: &str) -> Result<()> {
            self.0.rename(from, to).await
        }
        async fn delete(&self, inner: &str) -> Result<()> {
            self.0.delete(inner).await
        }
    }

    let root = Scratch::new("no-rename");
    fs::write(root.join("destination.txt"), b"original").unwrap();
    let remote = NoRename(folder_remote(&root));

    let error =
        match tauri::async_runtime::block_on(stage::open(&remote, "destination.txt", true, None)) {
            Ok(_) => panic!("a replace needs a rename"),
            Err(error) => error,
        };

    assert_eq!(error.kind, ErrorKind::Unsupported);
    assert!(error.message.contains("advertises server-side copy"));
    assert!(leftovers(&root).is_empty());
}

#[test]
fn a_short_read_never_completes_a_copy() {
    check_length("test", "source.txt", 8, 8).expect("an exact range is accepted");

    let error = check_length("test", "source.txt", 8, 3).expect_err("a short read is refused");
    assert_eq!(error.kind, ErrorKind::RemoteFailed);
    assert_eq!(error.path.as_deref(), Some("remote://test/source.txt"));
    assert!(error.message.contains("expected 8 bytes, received 3"));
}

#[test]
fn an_item_of_unknown_kind_stops_a_folder_copy() {
    let error = unknown_kind("test", "Folder/mystery");

    assert_eq!(error.kind, ErrorKind::RemoteFailed);
    assert_eq!(error.path.as_deref(), Some("remote://test/Folder/mystery"));
}

#[test]
fn a_replacing_download_commits_the_whole_file() {
    let remote_root = Scratch::new("down");
    let local_root = Scratch::new("down-dst");
    fs::write(remote_root.join("source.txt"), b"replacement").unwrap();
    let destination = local_root.join("destination.txt");
    fs::write(&destination, b"original").unwrap();
    let remote = folder_remote(&remote_root);

    tauri::async_runtime::block_on(copy_down(
        &remote,
        &at("source.txt"),
        &destination,
        true,
        &TransferControl::default(),
    ))
    .expect("the download replaces the file");

    assert_eq!(fs::read(&destination).unwrap(), b"replacement");
    assert!(leftovers(&local_root).is_empty());
}

#[test]
fn a_download_of_several_chunks_arrives_whole() {
    let remote_root = Scratch::new("down-big");
    let local_root = Scratch::new("down-big-dst");
    let contents: Vec<u8> = (0..(CHUNK * 3 + 17)).map(|i| (i % 251) as u8).collect();
    fs::write(remote_root.join("big.bin"), &contents).unwrap();
    let destination = local_root.join("big.bin");
    let remote = folder_remote(&remote_root);

    tauri::async_runtime::block_on(copy_down(
        &remote,
        &at("big.bin"),
        &destination,
        false,
        &TransferControl::default(),
    ))
    .expect("the download completes");

    assert_eq!(fs::read(&destination).unwrap(), contents);
}

#[test]
fn a_replacing_download_stopped_before_a_read_leaves_the_old_file() {
    let remote_root = Scratch::new("down-stop");
    let local_root = Scratch::new("down-stop-dst");
    fs::write(remote_root.join("source.txt"), b"replacement").unwrap();
    let destination = local_root.join("destination.txt");
    fs::write(&destination, b"original").unwrap();
    let remote = folder_remote(&remote_root);

    let error = tauri::async_runtime::block_on(copy_file_down_with(
        &remote,
        &at("source.txt"),
        "source.txt",
        &destination,
        true,
        &mut FileRun::new(&TransferControl::default(), "source".to_string()),
        || {
            Err(Error::new(
                ErrorKind::RemoteFailed,
                "Injected read failure.",
            ))
        },
    ))
    .expect_err("the injected failure stops the download");

    assert_eq!(error.kind, ErrorKind::RemoteFailed);
    assert_untouched(&local_root, &destination);
}

#[test]
fn a_download_whose_local_write_fails_leaves_the_old_file() {
    let root = Scratch::new("down-write");
    let destination = root.join("destination.txt");
    fs::write(&destination, b"original").unwrap();
    let mut download = Download::new(&destination, true).expect("open the stage");

    let error = download
        .write_all_with(b"replacement", |file, bytes| {
            file.write_all(&bytes[..3])?;
            Err(std::io::Error::new(
                std::io::ErrorKind::WriteZero,
                "injected local write failure",
            ))
        })
        .expect_err("the injected failure stops the write");
    drop(download);

    assert_eq!(error.kind, ErrorKind::Io);
    assert_untouched(&root, &destination);
}

#[test]
fn a_download_whose_flush_fails_is_never_committed() {
    let root = Scratch::new("down-flush");
    let destination = root.join("destination.txt");
    fs::write(&destination, b"original").unwrap();
    let mut download = Download::new(&destination, true).expect("open the stage");
    download.write_all(b"replacement").expect("stage the bytes");

    let error = download
        .finish_with(
            |_file, _staged, _destination| {
                Err(Error::new(ErrorKind::Io, "Injected flush failure."))
            },
            |_stage, _destination| panic!("no commit after a failed flush"),
        )
        .expect_err("the injected failure stops the download");

    assert_eq!(error.kind, ErrorKind::Io);
    assert_untouched(&root, &destination);
}

#[test]
fn a_download_whose_commit_fails_leaves_the_old_file() {
    let root = Scratch::new("down-commit");
    let destination = root.join("destination.txt");
    fs::write(&destination, b"original").unwrap();
    let mut download = Download::new(&destination, true).expect("open the stage");
    download.write_all(b"replacement").expect("stage the bytes");

    let error = download
        .finish_with(
            |file, _staged, _destination| {
                file.flush().unwrap();
                file.sync_all().unwrap();
                Ok(())
            },
            |_stage, _destination| Err(Error::new(ErrorKind::Io, "Injected commit failure.")),
        )
        .expect_err("the injected failure stops the download");

    assert_eq!(error.kind, ErrorKind::Io);
    assert_untouched(&root, &destination);
}

#[test]
fn links_are_followed_or_refused_on_upload_never_kept() {
    let local_root = Scratch::new("links");
    let target = local_root.join("target.txt");
    fs::write(&target, b"data").unwrap();
    let link = local_root.join("link.txt");
    symlink(&target, &link).unwrap();

    let error = local::source(&link, Symlinks::Preserve).expect_err("links can't be kept");
    assert_eq!(error.kind, ErrorKind::Unsupported);
    assert_eq!(error.path.as_deref(), Some(link.to_string_lossy().as_ref()));

    let followed = local::source(&link, Symlinks::Follow).expect("follow the link");
    assert!(followed.is_file());
    assert_eq!(followed.len(), 4);
}

#[test]
fn a_folder_upload_refuses_a_link_back_up_the_tree() {
    let local_root = Scratch::new("cycle");
    let remote_root = Scratch::new("cycle-dst");
    let folder = local_root.join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("file.txt"), b"x").unwrap();
    symlink(&folder, folder.join("again")).unwrap();
    let remote = folder_remote(&remote_root);

    let error = tauri::async_runtime::block_on(copy_up(
        &remote,
        &folder,
        &at("folder"),
        false,
        Symlinks::Follow,
        &TransferControl::default(),
    ))
    .expect_err("the cycle stops the upload");

    assert_eq!(error.kind, ErrorKind::Cycle);
    assert!(
        !remote_root.join("folder").exists(),
        "a failed upload that wasn't overwriting is cleaned up"
    );
}

/// A job with an id, so it can be paused and cancelled, and its control.
fn controlled_job() -> (crate::jobs::JobCtx, TransferControl) {
    let job =
        crate::jobs::JobCtx::detached(crate::jobs::Jobs::default(), Some("job-1".to_string()));
    let ctl = TransferControl::of(&job);
    (job, ctl)
}

/// Waits until `job` has stopped for its pause, failing after five seconds.
fn wait_parked(job: &crate::jobs::JobCtx) {
    let control = job.control().expect("has an id");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !control.is_parked() {
        assert!(
            std::time::Instant::now() < deadline,
            "the copy never stopped"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn contents_of(len: u64) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

#[test]
fn a_download_counts_its_bytes_and_its_file() {
    let remote_root = Scratch::new("count-down");
    let local_root = Scratch::new("count-down-dst");
    let contents = contents_of(CHUNK * 3 + 17);
    fs::write(remote_root.join("big.bin"), &contents).unwrap();
    let remote = folder_remote(&remote_root);
    let (job, ctl) = controlled_job();

    tauri::async_runtime::block_on(copy_down(
        &remote,
        &at("big.bin"),
        &local_root.join("big.bin"),
        false,
        &ctl,
    ))
    .expect("downloaded");

    let progress = job.meter().snapshot();
    assert_eq!(progress.processed_bytes, contents.len() as u64);
    assert_eq!(progress.processed_entries, 1);
    assert_eq!(progress.current_bytes, contents.len() as u64);
}

#[test]
fn an_upload_of_a_folder_counts_every_file_and_folder() {
    let local_root = Scratch::new("count-up");
    let remote_root = Scratch::new("count-up-dst");
    let folder = local_root.join("folder");
    fs::create_dir_all(folder.join("inner")).unwrap();
    fs::write(folder.join("a.txt"), b"aaaa").unwrap();
    fs::write(folder.join("inner/b.txt"), b"bb").unwrap();
    let remote = folder_remote(&remote_root);
    let (job, ctl) = controlled_job();

    tauri::async_runtime::block_on(copy_up(
        &remote,
        &folder,
        &at("folder"),
        false,
        Symlinks::Preserve,
        &ctl,
    ))
    .expect("uploaded");

    let progress = job.meter().snapshot();
    assert_eq!(progress.processed_bytes, 6);
    assert_eq!(progress.processed_entries, 4, "two folders and two files");
}

#[test]
fn a_paused_upload_holds_mid_file_and_finishes_after_resume() {
    let local_root = Scratch::new("pause-up");
    let remote_root = Scratch::new("pause-up-dst");
    let contents = contents_of(CHUNK * 4);
    let source = local_root.join("big.bin");
    fs::write(&source, &contents).unwrap();
    let remote = folder_remote(&remote_root);
    let (job, ctl) = controlled_job();
    let control = job.control().expect("has an id").clone();

    let watcher = {
        let job = job.clone();
        std::thread::spawn(move || {
            wait_parked(&job);
            let held = job.meter().snapshot().processed_bytes;
            std::thread::sleep(std::time::Duration::from_millis(150));
            let still = job.meter().snapshot().processed_bytes;
            job.control().expect("has an id").resume();
            (held, still)
        })
    };

    let mut writes = 0;
    tauri::async_runtime::block_on(copy_file_up_with(
        &remote,
        &source,
        &at("big.bin"),
        false,
        &mut FileRun::new(&ctl, "big.bin".to_string()),
        |point| {
            if point == Point::Write {
                writes += 1;
                if writes == 2 {
                    control.pause();
                }
            }
            Ok(())
        },
    ))
    .expect("the upload finishes after resume");

    let (held, still) = watcher.join().expect("the watcher ran");
    assert_eq!(held, CHUNK * 2, "stopped after the chunk being written");
    assert_eq!(still, held, "no bytes moved while paused");
    assert_eq!(fs::read(remote_root.join("big.bin")).unwrap(), contents);
}

#[test]
fn cancelling_a_replacing_upload_mid_file_leaves_the_old_file_and_no_stage() {
    let local_root = Scratch::new("cancel-up");
    let remote_root = Scratch::new("cancel-up-dst");
    let source = local_root.join("big.bin");
    fs::write(&source, contents_of(CHUNK * 4)).unwrap();
    let destination = remote_root.join("destination.txt");
    fs::write(&destination, b"original").unwrap();
    let remote = folder_remote(&remote_root);
    let (job, ctl) = controlled_job();
    let control = job.control().expect("has an id").clone();

    let mut writes = 0;
    let error = tauri::async_runtime::block_on(copy_file_up_with(
        &remote,
        &source,
        &at("destination.txt"),
        true,
        &mut FileRun::new(&ctl, "big.bin".to_string()),
        |point| {
            if point == Point::Write {
                writes += 1;
                if writes == 2 {
                    control.cancel();
                }
            }
            Ok(())
        },
    ))
    .expect_err("cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_untouched(&remote_root, &destination);
}

#[test]
fn cancelling_a_paused_new_download_leaves_nothing_at_the_destination() {
    let remote_root = Scratch::new("cancel-down");
    let local_root = Scratch::new("cancel-down-dst");
    fs::write(remote_root.join("big.bin"), contents_of(CHUNK * 4)).unwrap();
    let remote = folder_remote(&remote_root);
    let destination = local_root.join("big.bin");
    let (job, ctl) = controlled_job();
    job.control().expect("has an id").pause();

    let canceller = {
        let job = job.clone();
        std::thread::spawn(move || {
            wait_parked(&job);
            job.control().expect("has an id").cancel();
        })
    };

    let error = tauri::async_runtime::block_on(copy_down(
        &remote,
        &at("big.bin"),
        &destination,
        false,
        &ctl,
    ))
    .expect_err("cancelled");
    canceller.join().expect("the canceller ran");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(!destination.exists());
    assert!(leftovers(&local_root).is_empty());
}

#[test]
fn a_file_starts_again_once_only_after_a_pause_and_never_after_a_cancel() {
    let (job, ctl) = controlled_job();
    let failure = Error::new(ErrorKind::RemoteFailed, "The stream timed out.");
    let cancel = Error::new(ErrorKind::Cancelled, "The file operation was cancelled.");

    let mut unpaused = FileRun::new(&ctl, "a".to_string());
    unpaused.start(10);
    assert!(!unpaused.again_after(&failure), "no pause, no second go");

    let mut paused = FileRun::new(&ctl, "b".to_string());
    paused.start(100);
    paused.wrote(60);
    paused.paused = true;
    assert!(!paused.again_after(&cancel), "a cancel is final");
    assert!(paused.again_after(&failure));
    assert_eq!(
        job.meter().snapshot().processed_bytes,
        0,
        "its bytes are taken back"
    );

    paused.start(100);
    paused.paused = true;
    assert!(!paused.again_after(&failure), "only once");
}

#[test]
fn counting_a_remote_folder_adds_up_its_listings() {
    let root = Scratch::new("count-remote");
    fs::create_dir_all(root.join("folder/inner/deeper")).unwrap();
    fs::write(root.join("folder/a.txt"), b"aaaa").unwrap();
    fs::write(root.join("folder/inner/b.txt"), b"bb").unwrap();
    fs::write(root.join("folder/inner/deeper/c.txt"), b"c").unwrap();
    fs::write(root.join("lone.txt"), b"12345").unwrap();
    let remote = folder_remote(&root);
    let quiet = TransferControl::default();

    let folder = tauri::async_runtime::block_on(count(&remote, "folder", &quiet)).expect("counted");
    let lone = tauri::async_runtime::block_on(count(&remote, "lone.txt", &quiet)).expect("counted");

    assert_eq!(
        folder,
        Counted {
            bytes: 7,
            entries: 6
        }
    );
    assert_eq!(
        lone,
        Counted {
            bytes: 5,
            entries: 1
        }
    );
}

#[test]
fn counting_stops_at_a_cancel() {
    let root = Scratch::new("count-cancel");
    fs::create_dir_all(root.join("folder")).unwrap();
    let remote = folder_remote(&root);
    let (job, ctl) = controlled_job();
    job.control().expect("has an id").cancel();

    let error =
        tauri::async_runtime::block_on(count(&remote, "folder", &ctl)).expect_err("cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
}

#[test]
fn tool_downloads_a_single_remote_file_and_rejects_a_directory() {
    let remote = Scratch::new("tools-remote");
    let local = Scratch::new("tools-copies");
    fs::create_dir(remote.join("photos")).unwrap();
    fs::write(remote.join("photos/selected"), b"selected").unwrap();
    fs::write(remote.join("photos/other"), b"other").unwrap();
    let source = folder_remote(&remote);
    tauri::async_runtime::block_on(async {
        assert!(require_file(&source, &at("photos")).await.is_err());
        let selected = at("photos/selected");
        require_file(&source, &selected).await.unwrap();
        download_file(&source, &selected, &local.join("selected"))
            .await
            .unwrap();
    });
    assert_eq!(fs::read(local.join("selected")).unwrap(), b"selected");
    assert_eq!(fs::read_dir(&*local).unwrap().count(), 1);
}
