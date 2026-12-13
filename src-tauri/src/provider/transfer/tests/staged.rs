//! A job's new remote items, written whole into a stage named for the job
//! and renamed into place only once complete.

use std::fs;
use std::path::{Path, PathBuf};

use super::*;
use crate::copier::{rename_no_replace, stage_name};
use crate::jobs::JobCtx;
use crate::model::EntryDetails;
use crate::provider::{Caps, Listing, ReadFile, Walked, WriteFile};

/// The folder remote, able to rename without replacing as SMB and SFTP
/// can, which the folder service can't say it does.
struct Exclusive {
    dal: Dal,
    root: PathBuf,
}

impl Exclusive {
    fn new(root: &Path) -> Self {
        Self {
            dal: folder_remote(root),
            root: root.to_path_buf(),
        }
    }
}

#[async_trait::async_trait]
impl Provider for Exclusive {
    fn uri(&self, inner: &str) -> String {
        self.dal.uri(inner)
    }
    fn caps(&self) -> Caps {
        Caps {
            rename_if_absent: true,
            ..self.dal.caps()
        }
    }
    async fn list(&self, inner: &str) -> Result<Listing<'_>> {
        self.dal.list(inner).await
    }
    async fn walk(&self, inner: &str) -> Result<Vec<Walked>> {
        self.dal.walk(inner).await
    }
    async fn stat(&self, inner: &str) -> Result<Stat> {
        self.dal.stat(inner).await
    }
    async fn lookup(&self, inner: &str) -> Result<Option<Stat>> {
        self.dal.lookup(inner).await
    }
    async fn details(&self, inner: &str) -> Result<EntryDetails> {
        self.dal.details(inner).await
    }
    async fn open_read(&self, inner: &str) -> Result<Box<dyn ReadFile>> {
        self.dal.open_read(inner).await
    }
    async fn open_write(&self, inner: &str, if_absent: bool) -> Result<Box<dyn WriteFile>> {
        self.dal.open_write(inner, if_absent).await
    }
    async fn create_folder(&self, inner: &str) -> Result<()> {
        self.dal.create_folder(inner).await
    }
    async fn create_file(&self, inner: &str) -> Result<()> {
        self.dal.create_file(inner).await
    }
    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.dal.rename(from, to).await
    }
    async fn rename_if_absent(&self, from: &str, to: &str) -> Result<()> {
        rename_no_replace(&self.root.join(from), &self.root.join(to)).map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                occupied(self.uri(to))
            } else {
                Error::io("Unable to rename", &self.root.join(from), error)
            }
        })
    }
    async fn copy_here(&self, from: &str, to: &str, if_absent: bool) -> Result<()> {
        self.dal.copy_here(from, to, if_absent).await
    }
    async fn delete(&self, inner: &str) -> Result<()> {
        self.dal.delete(inner).await
    }
    async fn remove_file(&self, inner: &str) -> Result<()> {
        self.dal.remove_file(inner).await
    }
}

/// The job's stage for its first item.
fn stage() -> String {
    stage_name("job-1", 0)
}

/// A job paused before it starts, and its control naming the first item's
/// stage.
fn paused_job() -> (JobCtx, TransferControl) {
    let (job, ctl) = controlled_job();
    job.control().expect("has an id").pause();
    (job, ctl.staged(Some(stage())))
}

/// Once `job` stops for its pause, runs `check` and resumes it, or cancels
/// it when `cancel` says so. A failed check still lets the job go, so the
/// test fails at the join rather than hanging.
fn while_parked(
    job: &JobCtx,
    cancel: bool,
    check: impl FnOnce() + Send + 'static,
) -> std::thread::JoinHandle<()> {
    let job = job.clone();
    std::thread::spawn(move || {
        let checked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            wait_parked(&job);
            check();
        }));
        let control = job.control().expect("has an id");
        if cancel {
            control.cancel();
        } else {
            control.resume();
        }
        if let Err(failure) = checked {
            std::panic::resume_unwind(failure);
        }
    })
}

/// Whether `folder` holds nothing but `wanted`, and perhaps the stage: a
/// file's stage is made at its first write on some services.
fn holds_only(folder: &Path, wanted: &[&str]) -> bool {
    let mut names = names(folder);
    names.retain(|name| *name != stage());
    names == wanted
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .expect("read the folder")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn an_upload_appears_only_once_complete() {
    let local_root = Scratch::new("staged-up");
    let remote_root = Scratch::new("staged-up-dst");
    let contents = contents_of(CHUNK * 3 + 5);
    fs::write(local_root.join("big.bin"), &contents).unwrap();
    let remote = Exclusive::new(&remote_root);
    let (job, ctl) = paused_job();

    let watched = remote_root.to_path_buf();
    let checker = while_parked(&job, false, move || {
        assert!(holds_only(&watched, &[]), "only the stage is there");
    });
    tauri::async_runtime::block_on(copy_up(
        &remote,
        &local_root.join("big.bin"),
        &at("big.bin"),
        false,
        Symlinks::Preserve,
        &ctl,
    ))
    .expect("uploaded");
    checker.join().expect("the check passed");

    assert_eq!(fs::read(remote_root.join("big.bin")).unwrap(), contents);
    assert_eq!(names(&remote_root), vec!["big.bin"]);
}

#[test]
fn a_folder_upload_appears_only_once_complete() {
    let local_root = Scratch::new("staged-up-folder");
    let remote_root = Scratch::new("staged-up-folder-dst");
    let folder = local_root.join("folder");
    fs::create_dir_all(folder.join("inner")).unwrap();
    fs::write(folder.join("a.txt"), b"aaaa").unwrap();
    fs::write(folder.join("inner/b.txt"), b"bb").unwrap();
    let remote = Exclusive::new(&remote_root);
    let (job, ctl) = paused_job();

    let watched = remote_root.to_path_buf();
    let checker = while_parked(&job, false, move || {
        assert_eq!(names(&watched), vec![stage()]);
    });
    tauri::async_runtime::block_on(copy_up(
        &remote,
        &folder,
        &at("folder"),
        false,
        Symlinks::Preserve,
        &ctl,
    ))
    .expect("uploaded");
    checker.join().expect("the check passed");

    assert_eq!(names(&remote_root), vec!["folder"]);
    assert_eq!(fs::read(remote_root.join("folder/a.txt")).unwrap(), b"aaaa");
    assert_eq!(
        fs::read(remote_root.join("folder/inner/b.txt")).unwrap(),
        b"bb"
    );
}

#[test]
fn a_cancelled_upload_leaves_nothing_behind() {
    let local_root = Scratch::new("staged-up-cancel");
    let remote_root = Scratch::new("staged-up-cancel-dst");
    let folder = local_root.join("folder");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("a.bin"), contents_of(CHUNK * 2)).unwrap();
    let remote = Exclusive::new(&remote_root);
    let (job, ctl) = paused_job();

    let canceller = while_parked(&job, true, || {});
    let error = tauri::async_runtime::block_on(copy_up(
        &remote,
        &folder,
        &at("folder"),
        false,
        Symlinks::Preserve,
        &ctl,
    ))
    .expect_err("cancelled");
    canceller.join().expect("the canceller ran");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(names(&remote_root).is_empty(), "no stage, no folder");
}

#[test]
fn what_appears_at_the_destination_during_an_upload_is_kept() {
    let local_root = Scratch::new("staged-up-late");
    let remote_root = Scratch::new("staged-up-late-dst");
    fs::write(local_root.join("a.txt"), b"ours").unwrap();
    let remote = Exclusive::new(&remote_root);
    let (job, ctl) = paused_job();

    let destination = remote_root.join("a.txt");
    let contender = destination.clone();
    let checker = while_parked(&job, false, move || {
        fs::write(&contender, b"theirs").unwrap();
    });
    let error = tauri::async_runtime::block_on(copy_up(
        &remote,
        &local_root.join("a.txt"),
        &at("a.txt"),
        false,
        Symlinks::Preserve,
        &ctl,
    ))
    .expect_err("the name was taken meanwhile");
    checker.join().expect("the contender was written");

    assert_eq!(error.kind, ErrorKind::Exists);
    assert_eq!(error.path.as_deref(), Some("remote://test/a.txt"));
    assert_eq!(fs::read(&destination).unwrap(), b"theirs");
    assert_eq!(names(&remote_root), vec!["a.txt"], "the stage is gone");
}

#[test]
fn a_taken_name_is_refused_before_anything_is_uploaded() {
    let local_root = Scratch::new("staged-up-taken");
    let remote_root = Scratch::new("staged-up-taken-dst");
    fs::create_dir_all(local_root.join("folder")).unwrap();
    fs::write(remote_root.join("folder"), b"a file").unwrap();
    let remote = Exclusive::new(&remote_root);
    let (_job, ctl) = controlled_job();

    for overwrite in [false, true] {
        let error = tauri::async_runtime::block_on(copy_up(
            &remote,
            &local_root.join("folder"),
            &at("folder"),
            overwrite,
            Symlinks::Preserve,
            &ctl.clone().staged(Some(stage())),
        ))
        .expect_err("refused");

        let expected = if overwrite {
            ErrorKind::TypeConflict
        } else {
            ErrorKind::Exists
        };
        assert_eq!(error.kind, expected);
        assert_eq!(names(&remote_root), vec!["folder"]);
    }
}

#[test]
fn a_replacing_upload_still_replaces_in_one_step() {
    let local_root = Scratch::new("staged-up-replace");
    let remote_root = Scratch::new("staged-up-replace-dst");
    fs::write(local_root.join("a.txt"), b"new").unwrap();
    fs::write(remote_root.join("a.txt"), b"old").unwrap();
    let remote = Exclusive::new(&remote_root);
    let (job, ctl) = paused_job();

    let watched = remote_root.to_path_buf();
    let checker = while_parked(&job, false, move || {
        assert_eq!(fs::read(watched.join("a.txt")).unwrap(), b"old");
        assert!(holds_only(&watched, &["a.txt"]));
    });
    tauri::async_runtime::block_on(copy_up(
        &remote,
        &local_root.join("a.txt"),
        &at("a.txt"),
        true,
        Symlinks::Preserve,
        &ctl,
    ))
    .expect("replaced");
    checker.join().expect("the check passed");

    assert_eq!(fs::read(remote_root.join("a.txt")).unwrap(), b"new");
    assert_eq!(names(&remote_root), vec!["a.txt"]);
}

#[test]
fn copies_on_one_remote_and_between_two_appear_only_once_complete() {
    let source_root = Scratch::new("staged-across-src");
    let target_root = Scratch::new("staged-across");
    fs::create_dir_all(source_root.join("folder")).unwrap();
    fs::write(source_root.join("folder/a.txt"), b"aaaa").unwrap();
    let source = Exclusive::new(&source_root);

    // On one remote, into a sibling of the source.
    let (job, ctl) = paused_job();
    let watched = source_root.to_path_buf();
    let checker = while_parked(&job, false, move || {
        assert_eq!(names(&watched), vec![stage(), "folder".to_string()]);
    });
    tauri::async_runtime::block_on(copy_across(
        &source,
        &at("folder"),
        &at("copy"),
        || async { unreachable!("one remote") },
        false,
        &ctl,
    ))
    .expect("copied on one remote");
    checker.join().expect("the check passed");
    assert_eq!(names(&source_root), vec!["copy", "folder"]);
    assert_eq!(fs::read(source_root.join("copy/a.txt")).unwrap(), b"aaaa");

    // Between two remotes.
    let target: Arc<dyn Provider> = Arc::new(Exclusive::new(&target_root));
    let other = RemoteRef {
        remote: "other".to_string(),
        inner: "folder".to_string(),
    };
    let (job, ctl) = paused_job();
    let watched = target_root.to_path_buf();
    let checker = while_parked(&job, false, move || {
        assert_eq!(names(&watched), vec![stage()]);
    });
    tauri::async_runtime::block_on(copy_across(
        &source,
        &at("folder"),
        &other,
        || async { Ok(target) },
        false,
        &ctl,
    ))
    .expect("copied between remotes");
    checker.join().expect("the check passed");
    assert_eq!(names(&target_root), vec!["folder"]);
    assert_eq!(fs::read(target_root.join("folder/a.txt")).unwrap(), b"aaaa");
}

#[test]
fn a_cancelled_copy_on_one_remote_leaves_nothing_behind() {
    let root = Scratch::new("staged-one-cancel");
    fs::create_dir_all(root.join("folder")).unwrap();
    fs::write(root.join("folder/a.txt"), b"aaaa").unwrap();
    let remote = Exclusive::new(&root);
    let (job, ctl) = paused_job();

    let canceller = while_parked(&job, true, || {});
    let error = tauri::async_runtime::block_on(copy_across(
        &remote,
        &at("folder"),
        &at("copy"),
        || async { unreachable!("one remote") },
        false,
        &ctl,
    ))
    .expect_err("cancelled");
    canceller.join().expect("the canceller ran");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(names(&root), vec!["folder"]);
}

#[test]
fn a_remote_that_cant_rename_without_replacing_is_written_in_place() {
    let local_root = Scratch::new("unstaged-up");
    let remote_root = Scratch::new("unstaged-up-dst");
    fs::create_dir_all(local_root.join("folder")).unwrap();
    fs::write(local_root.join("folder/a.txt"), b"aaaa").unwrap();
    let remote = folder_remote(&remote_root);
    let (job, ctl) = paused_job();

    let watched = remote_root.to_path_buf();
    let checker = while_parked(&job, false, move || {
        assert_eq!(names(&watched), vec!["folder"], "no stage");
    });
    tauri::async_runtime::block_on(copy_up(
        &remote,
        &local_root.join("folder"),
        &at("folder"),
        false,
        Symlinks::Preserve,
        &ctl,
    ))
    .expect("uploaded");
    checker.join().expect("the check passed");

    assert_eq!(fs::read(remote_root.join("folder/a.txt")).unwrap(), b"aaaa");
}

#[test]
fn a_download_appears_only_once_complete() {
    let remote_root = Scratch::new("staged-down");
    let local_root = Scratch::new("staged-down-dst");
    let contents = contents_of(CHUNK * 2 + 3);
    fs::create_dir_all(remote_root.join("folder")).unwrap();
    fs::write(remote_root.join("folder/big.bin"), &contents).unwrap();
    fs::write(remote_root.join("one.bin"), &contents).unwrap();
    let remote = folder_remote(&remote_root);

    for name in ["one.bin", "folder"] {
        let (job, ctl) = paused_job();
        let watched = local_root.to_path_buf();
        let before = names(&local_root);
        let checker = while_parked(&job, false, move || {
            let mut expected = before;
            expected.insert(0, stage());
            assert_eq!(names(&watched), expected, "only the stage is new");
        });
        tauri::async_runtime::block_on(copy_down(
            &remote,
            &at(name),
            &local_root.join(name),
            false,
            &ctl,
        ))
        .expect("downloaded");
        checker.join().expect("the check passed");
    }

    assert_eq!(names(&local_root), vec!["folder", "one.bin"]);
    assert_eq!(fs::read(local_root.join("one.bin")).unwrap(), contents);
    assert_eq!(
        fs::read(local_root.join("folder/big.bin")).unwrap(),
        contents
    );
}

#[test]
fn a_cancelled_folder_download_leaves_nothing_behind() {
    let remote_root = Scratch::new("staged-down-cancel");
    let local_root = Scratch::new("staged-down-cancel-dst");
    fs::create_dir_all(remote_root.join("folder")).unwrap();
    fs::write(remote_root.join("folder/a.bin"), contents_of(CHUNK * 2)).unwrap();
    let remote = folder_remote(&remote_root);
    let (job, ctl) = paused_job();

    let canceller = while_parked(&job, true, || {});
    let error = tauri::async_runtime::block_on(copy_down(
        &remote,
        &at("folder"),
        &local_root.join("folder"),
        false,
        &ctl,
    ))
    .expect_err("cancelled");
    canceller.join().expect("the canceller ran");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(names(&local_root).is_empty());
}

#[test]
fn a_download_whose_name_was_taken_meanwhile_keeps_what_is_there() {
    let remote_root = Scratch::new("staged-down-late");
    let local_root = Scratch::new("staged-down-late-dst");
    fs::write(remote_root.join("a.txt"), b"ours").unwrap();
    let remote = folder_remote(&remote_root);
    let (job, ctl) = paused_job();

    let destination = local_root.join("a.txt");
    let contender = destination.clone();
    let checker = while_parked(&job, false, move || {
        fs::write(&contender, b"theirs").unwrap();
    });
    let error =
        tauri::async_runtime::block_on(copy_down(&remote, &at("a.txt"), &destination, false, &ctl))
            .expect_err("the name was taken meanwhile");
    checker.join().expect("the contender was written");

    assert_eq!(error.kind, ErrorKind::Exists);
    assert_eq!(fs::read(&destination).unwrap(), b"theirs");
    assert_eq!(names(&local_root), vec!["a.txt"]);
}
