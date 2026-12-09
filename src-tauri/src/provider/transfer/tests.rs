use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use super::*;
use crate::backend::scratch::Scratch;
use crate::provider::dal::Dal;
use crate::remote::RemoteConfig;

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
        let mut staged = stage::open(&remote, "destination.txt", false).await?;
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

    let error = match tauri::async_runtime::block_on(stage::open(&remote, "destination.txt", true))
    {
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

    tauri::async_runtime::block_on(copy_down(&remote, &at("source.txt"), &destination, true))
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

    tauri::async_runtime::block_on(copy_down(&remote, &at("big.bin"), &destination, false))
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
    ))
    .expect_err("the cycle stops the upload");

    assert_eq!(error.kind, ErrorKind::Cycle);
    assert!(
        !remote_root.join("folder").exists(),
        "a failed upload that wasn't overwriting is cleaned up"
    );
}
