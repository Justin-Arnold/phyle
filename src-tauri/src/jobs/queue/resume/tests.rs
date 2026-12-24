//! Resume and Dismiss after a quit or crash: each state a job can be cut
//! short in is built on disk and in what the journal kept, then the job is
//! resumed or dismissed.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use super::*;
use crate::backend::scratch::Scratch;
use crate::copier::stage_name;
use crate::jobs::queue::request::RenameStep;
use crate::jobs::{Jobs, Positions};
use crate::model::ItemStatus;
use crate::transfer::Disposal;

const JOB: &str = "copy-9";

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tauri::async_runtime::block_on(future)
}

fn text(path: &Path) -> String {
    Scratch::text(path)
}

/// What the journal kept of an item.
fn kept(position: u32, from: &Path, to: Option<&Path>) -> StoredItem {
    StoredItem {
        position,
        source: text(from),
        target: to.map(text),
        options: None,
        phase: ItemPhase::Pending,
        stage_ino: None,
        snapshot: None,
        error: None,
    }
}

fn transfer(items: &[(&Path, &Path)]) -> Transfer {
    Transfer {
        items: items
            .iter()
            .map(|(from, to)| BatchItem {
                from: text(from),
                to: text(to),
                overwrite: false,
                symlink_mode: Default::default(),
            })
            .collect(),
        max_concurrency: Some(1),
    }
}

/// The job, with each kept item at its position.
fn job_for(items: &[StoredItem]) -> JobCtx {
    JobCtx::detached(Jobs::default(), Some(JOB.to_string())).with_positions(std::sync::Arc::new(
        Positions::new(
            items
                .iter()
                .map(|item| (item.position, item.source.clone(), item.target.clone())),
        ),
    ))
}

fn resumed(request: JobRequest, items: Vec<StoredItem>) -> Outcome {
    resumed_with(request, items, None)
}

fn resumed_with(request: JobRequest, items: Vec<StoredItem>, cursor: Option<String>) -> Outcome {
    let job = job_for(&items);
    let kept = Kept { items, cursor };
    block_on(resume(&job, &Remotes::default(), request, &kept, None)).expect("resumed")
}

fn statuses(outcome: &Outcome) -> Vec<ItemStatus> {
    let Outcome::Batch { report } = outcome else {
        panic!("a batch: {outcome:?}");
    };
    report.items.iter().map(|item| item.status).collect()
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_copy_placed_but_not_marked_done_is_proven_by_its_inode() {
    let root = Scratch::new("resume-proven");
    let (from, to) = (root.join("a.txt"), root.join("b.txt"));
    fs::write(&from, b"source").unwrap();
    // What the stage held when the crash came: not like the source at all.
    fs::write(&to, b"placed").unwrap();
    let mut item = kept(0, &from, Some(&to));
    item.stage_ino = Some(fs::metadata(&to).unwrap().ino());

    let outcome = resumed(JobRequest::Copy(transfer(&[(&from, &to)])), vec![item]);

    assert_eq!(statuses(&outcome), vec![ItemStatus::Completed]);
    assert_eq!(fs::read(&to).unwrap(), b"placed", "not copied again");
}

#[test]
fn a_copy_cut_short_in_its_stage_carries_on_and_its_stage_goes() {
    let root = Scratch::new("resume-staged");
    let (from, to) = (root.join("folder"), root.join("copy"));
    fs::create_dir_all(from.join("inner")).unwrap();
    fs::write(from.join("inner/a.txt"), b"aaaa").unwrap();
    let stage = root.join(stage_name(JOB, 0));
    fs::create_dir_all(stage.join("inner")).unwrap();
    fs::write(stage.join("inner/a.txt"), b"a").unwrap();

    let outcome = resumed(
        JobRequest::Copy(transfer(&[(&from, &to)])),
        vec![kept(0, &from, Some(&to))],
    );

    assert_eq!(statuses(&outcome), vec![ItemStatus::Completed]);
    assert_eq!(fs::read(to.join("inner/a.txt")).unwrap(), b"aaaa");
    assert_eq!(names(&root), vec!["copy", "folder"]);
}

#[test]
fn a_copy_whose_destination_is_someone_elses_is_refused_not_replaced() {
    let root = Scratch::new("resume-taken");
    let (from, to) = (root.join("a.txt"), root.join("b.txt"));
    fs::write(&from, b"source").unwrap();
    fs::write(&to, b"theirs!").unwrap();

    let outcome = resumed(
        JobRequest::Copy(transfer(&[(&from, &to)])),
        vec![kept(0, &from, Some(&to))],
    );

    assert_eq!(statuses(&outcome), vec![ItemStatus::Failed]);
    assert_eq!(fs::read(&to).unwrap(), b"theirs!");
}

#[test]
fn a_moves_placed_copy_lets_its_unchanged_source_go() {
    let root = Scratch::new("resume-move");
    let (from, to) = (root.join("a.txt"), root.join("b.txt"));
    fs::write(&from, b"source").unwrap();
    copied_as_the_copier_does_a_file(&from, &to);
    let mut item = kept(0, &from, Some(&to));
    item.stage_ino = Some(fs::metadata(&to).unwrap().ino());
    item.snapshot = Snapshot::take(&text(&from)).map(|snapshot| snapshot.stored());

    let outcome = resumed(JobRequest::Move(transfer(&[(&from, &to)])), vec![item]);

    assert_eq!(statuses(&outcome), vec![ItemStatus::Completed]);
    assert!(!from.exists());
    assert_eq!(fs::read(&to).unwrap(), b"source");
}

#[test]
fn a_moves_source_changed_since_its_copy_is_kept_and_said() {
    let root = Scratch::new("resume-move-changed");
    let (from, to) = (root.join("a.txt"), root.join("b.txt"));
    fs::write(&from, b"source").unwrap();
    copied_as_the_copier_does_a_file(&from, &to);
    let mut item = kept(0, &from, Some(&to));
    item.stage_ino = Some(fs::metadata(&to).unwrap().ino());
    item.snapshot = Snapshot::take(&text(&from)).map(|snapshot| snapshot.stored());
    fs::write(&from, b"edited after the copy").unwrap();

    let outcome = resumed(JobRequest::Move(transfer(&[(&from, &to)])), vec![item]);

    let Outcome::Batch { report } = &outcome else {
        panic!("a batch");
    };
    assert_eq!(report.items[0].status, ItemStatus::Failed);
    assert!(report.items[0].errors[0]
        .message
        .contains("original was kept"));
    assert_eq!(fs::read(&from).unwrap(), b"edited after the copy");
}

#[test]
fn a_move_whose_source_is_gone_is_done_and_the_rest_move() {
    let root = Scratch::new("resume-move-rest");
    let (gone, moved) = (root.join("a.txt"), root.join("moved-a.txt"));
    let (left, to) = (root.join("b.txt"), root.join("moved-b.txt"));
    fs::write(&moved, b"a").unwrap();
    fs::write(&left, b"b").unwrap();

    let outcome = resumed(
        JobRequest::Move(transfer(&[(&gone, &moved), (&left, &to)])),
        vec![kept(0, &gone, Some(&moved)), kept(1, &left, Some(&to))],
    );

    assert_eq!(
        statuses(&outcome),
        vec![ItemStatus::Completed, ItemStatus::Completed]
    );
    assert_eq!(names(&root), vec!["moved-a.txt", "moved-b.txt"]);
}

#[test]
fn a_delete_carries_on_down_its_list() {
    let root = Scratch::new("resume-delete");
    let paths = ["a", "b", "c"].map(|name| root.join(name));
    fs::write(&paths[1], b"b").unwrap();
    fs::write(&paths[2], b"c").unwrap();
    let items = paths
        .iter()
        .enumerate()
        .map(|(position, path)| kept(position as u32, path, None))
        .collect();

    let outcome = resumed(
        JobRequest::Delete(Delete {
            paths: paths.iter().map(|path| text(path)).collect(),
            disposal: Disposal::Permanent,
        }),
        items,
    );

    assert_eq!(statuses(&outcome), vec![ItemStatus::Completed; 3]);
    assert!(names(&root).is_empty());
}

#[test]
fn a_sync_stopped_after_its_trash_copies_the_rest() {
    let root = Scratch::new("resume-sync");
    let (from, trashed, to) = (
        root.join("new.txt"),
        root.join("old.txt"),
        root.join("copy.txt"),
    );
    fs::write(&from, b"new").unwrap();
    let items = vec![kept(0, &trashed, None), kept(0, &from, Some(&to))];

    let outcome = resumed(
        JobRequest::Sync(FolderSync {
            trash: vec![text(&trashed)],
            items: transfer(&[(&from, &to)]).items,
            max_concurrency: Some(1),
        }),
        items,
    );

    let Outcome::Synced { trashed, copied } = outcome else {
        panic!("a sync");
    };
    assert_eq!(trashed.items[0].status, ItemStatus::Completed);
    assert_eq!(copied.items[0].status, ItemStatus::Completed);
    assert_eq!(fs::read(&to).unwrap(), b"new");
}

/// A swap of `a` and `b` through `t0`: three steps.
fn swap(folder: &Path) -> Rename {
    let step = |item: &str, from: &str, to: &str| RenameStep {
        from: text(&folder.join(from)),
        to: text(&folder.join(to)),
        item: text(&folder.join(item)),
    };
    Rename {
        steps: vec![
            step("a", "a", "t0"),
            step("b", "b", "a"),
            step("a", "t0", "b"),
        ],
    }
}

/// The folder as the swap left it after `taken` steps forward, then
/// `undone` of them undone.
fn swapped_to(folder: &Path, taken: usize, undone: usize) {
    for name in ["a", "b", "t0"] {
        let _ = fs::remove_file(folder.join(name));
    }
    fs::write(folder.join("a"), "A").unwrap();
    fs::write(folder.join("b"), "B").unwrap();
    let steps = [("a", "t0"), ("b", "a"), ("t0", "b")];
    for (from, to) in &steps[..taken] {
        fs::rename(folder.join(from), folder.join(to)).unwrap();
    }
    for (from, to) in steps[..taken].iter().rev().take(undone) {
        fs::rename(folder.join(to), folder.join(from)).unwrap();
    }
}

fn contents(folder: &Path) -> Vec<(String, String)> {
    names(folder)
        .into_iter()
        .map(|name| {
            let held = fs::read_to_string(folder.join(&name)).unwrap();
            (name, held)
        })
        .collect()
}

fn pairs(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter()
        .map(|(name, held)| (name.to_string(), held.to_string()))
        .collect()
}

#[test]
fn a_rename_cut_short_at_any_step_carries_on_to_the_end() {
    let root = Scratch::new("resume-rename");
    let folder = root.join("");
    for step in 0..3 {
        for happened in [false, true] {
            swapped_to(&root, step + usize::from(happened), 0);
            let cursor = super::super::run::cursor(step, false);

            let outcome = resumed_with(JobRequest::Rename(swap(&folder)), Vec::new(), Some(cursor));

            let Outcome::Renamed { renamed } = outcome else {
                panic!("a rename");
            };
            assert!(
                renamed.failure.is_none() && renamed.stuck.is_none() && !renamed.cancelled,
                "step {step}, happened {happened}: {renamed:?}"
            );
            assert_eq!(
                contents(&root),
                pairs(&[("a", "B"), ("b", "A")]),
                "step {step}, happened {happened}"
            );
        }
    }
}

#[test]
fn a_rename_cut_short_putting_names_back_finishes_putting_them_back() {
    let root = Scratch::new("resume-rename-back");
    let folder = root.join("");
    // Two steps taken, then undoing: about to undo step 1, then step 0.
    for (step, undone) in [(1, 0), (1, 1), (0, 1), (0, 2)] {
        swapped_to(&root, 2, undone);
        let cursor = super::super::run::cursor(step, true);

        let outcome = resumed_with(JobRequest::Rename(swap(&folder)), Vec::new(), Some(cursor));

        let Outcome::Renamed { renamed } = outcome else {
            panic!("a rename");
        };
        assert!(renamed.cancelled && renamed.stuck.is_none(), "{renamed:?}");
        assert_eq!(
            contents(&root),
            pairs(&[("a", "A"), ("b", "B")]),
            "undoing step {step}, {undone} undone"
        );
    }
}

#[test]
fn dismissing_an_interrupted_rename_puts_its_names_back() {
    let root = Scratch::new("discard-rename");
    swapped_to(&root, 2, 0);
    let kept = Kept {
        items: Vec::new(),
        cursor: Some(super::super::run::cursor(2, false)),
    };

    block_on(discard(
        &Remotes::default(),
        "rename-1",
        JobRequest::Rename(swap(&root.join(""))),
        &kept,
    ));

    assert_eq!(contents(&root), pairs(&[("a", "A"), ("b", "B")]));
}

#[test]
fn dismissing_removes_the_jobs_stages_and_only_its_own() {
    let root = Scratch::new("discard-stages");
    let (from, to) = (root.join("from.txt"), root.join("to.txt"));
    fs::write(&from, b"from").unwrap();
    fs::write(root.join(stage_name(JOB, 0)), b"stage").unwrap();
    fs::create_dir_all(root.join(format!(".phyle-{JOB}-0.Xy12ab"))).unwrap();
    fs::write(root.join(format!(".phyle-{JOB}.tmp")), b"pack").unwrap();
    fs::write(root.join(stage_name("copy-90", 0)), b"another job's").unwrap();
    fs::write(root.join(".phyle-stage-0123"), b"no job's").unwrap();

    block_on(discard(
        &Remotes::default(),
        JOB,
        JobRequest::Copy(transfer(&[(&from, &to)])),
        &Kept {
            items: vec![kept(0, &from, Some(&to))],
            cursor: None,
        },
    ));

    assert_eq!(
        names(&root),
        vec![
            ".phyle-copy-90-0.tmp".to_string(),
            ".phyle-stage-0123".to_string(),
            "from.txt".to_string(),
        ]
    );
}

#[test]
fn a_stage_is_known_by_its_job_and_position() {
    assert!(is_stage_of(".phyle-copy-9-0.tmp", "copy-9"));
    assert!(is_stage_of(".phyle-copy-9-12.Ab3xYz", "copy-9"));
    assert!(is_stage_of(".phyle-copy-9.tmp", "copy-9"));
    assert!(is_stage_of(".phyle-copy-9.Archive.zip", "copy-9"));
    assert!(!is_stage_of(".phyle-copy-90-0.tmp", "copy-9"));
    assert!(!is_stage_of(".phyle-copy-9-x.tmp", "copy-9"));
    assert!(!is_stage_of(".phyle-copy-9-", "copy-9"));
    assert!(!is_stage_of("copy-9-0.tmp", "copy-9"));
}

#[test]
fn a_folder_of_a_path_keeps_its_kind() {
    assert_eq!(parent_of("/home/a/b.txt").as_deref(), Some("/home/a"));
    assert_eq!(parent_of("/b.txt").as_deref(), Some("/"));
    assert_eq!(
        parent_of("remote://nas/Media/b.txt").as_deref(),
        Some("remote://nas/Media")
    );
    assert_eq!(
        parent_of("remote://nas/b.txt").as_deref(),
        Some("remote://nas")
    );
}

/// Copies the file `from` to `to`, keeping its times, as the copier does.
fn copied_as_the_copier_does_a_file(from: &Path, to: &Path) {
    fs::copy(from, to).unwrap();
    let modified = fs::metadata(from).unwrap().modified().unwrap();
    fs::File::options()
        .write(true)
        .open(to)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
}

/// Copies the folder `from` to `to`, each file keeping its times, as the
/// copier does.
fn copied_as_the_copier_does(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap().flatten() {
        let (source, copy) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            copied_as_the_copier_does(&source, &copy);
            continue;
        }
        copied_as_the_copier_does_a_file(&source, &copy);
    }
}

/// A folder move placed at `to` from `from`, as the journal kept it.
fn folder_move(root: &Path) -> (std::path::PathBuf, std::path::PathBuf, StoredItem) {
    let (from, to) = (root.join("folder"), root.join("moved"));
    fs::create_dir_all(from.join("inner")).unwrap();
    fs::write(from.join("x.txt"), b"x").unwrap();
    fs::write(from.join("inner/y.txt"), b"yy").unwrap();
    copied_as_the_copier_does(&from, &to);
    let mut item = kept(0, &from, Some(&to));
    item.stage_ino = Some(fs::metadata(&to).unwrap().ino());
    item.snapshot = Snapshot::take(&text(&from)).map(|snapshot| snapshot.stored());
    (from, to, item)
}

#[test]
fn a_folder_move_cut_short_removing_its_source_finishes_removing_it() {
    let root = Scratch::new("resume-move-half");
    let (from, to, item) = folder_move(&root);
    fs::remove_file(from.join("x.txt")).unwrap();

    let outcome = resumed(JobRequest::Move(transfer(&[(&from, &to)])), vec![item]);

    assert_eq!(statuses(&outcome), vec![ItemStatus::Completed]);
    assert!(!from.exists());
    assert_eq!(fs::read(to.join("inner/y.txt")).unwrap(), b"yy");
}

#[test]
fn a_folder_moves_source_with_a_file_its_copy_lacks_is_kept() {
    let root = Scratch::new("resume-move-short");
    let (from, to, item) = folder_move(&root);
    fs::remove_file(to.join("inner/y.txt")).unwrap();

    let outcome = resumed(JobRequest::Move(transfer(&[(&from, &to)])), vec![item]);

    assert_eq!(statuses(&outcome), vec![ItemStatus::Failed]);
    assert_eq!(fs::read(from.join("inner/y.txt")).unwrap(), b"yy");
}

#[test]
fn a_folder_moves_source_edited_since_its_copy_is_kept() {
    let root = Scratch::new("resume-move-edited");
    let (from, to, item) = folder_move(&root);
    fs::write(from.join("inner/y.txt"), b"edited").unwrap();

    let outcome = resumed(JobRequest::Move(transfer(&[(&from, &to)])), vec![item]);

    assert_eq!(statuses(&outcome), vec![ItemStatus::Failed]);
    assert_eq!(fs::read(from.join("inner/y.txt")).unwrap(), b"edited");
}

/// A real crash: a copy of this test binary runs a copy job on a real
/// store and is killed with SIGKILL partway through a folder; the store is
/// opened again, as at the next start, and the job resumed.
mod crash {
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use futures::future::BoxFuture;

    use super::*;
    use crate::db::Db;
    use crate::jobs::queue::places::Place;
    use crate::jobs::queue::{DbJournal, Emitter, JobStart, JobState, JobStatus, Queue, Runner};

    /// The folder the child works in; set only for the child.
    const FOLDER: &str = "PHYLE_TEST_CRASH_FOLDER";
    const FILES: usize = 2000;
    const PATIENCE: Duration = Duration::from_secs(30);

    /// Runs jobs on local paths, as the app does.
    struct Local;

    impl Runner for Local {
        fn places<'a>(&'a self, _request: &'a JobRequest) -> BoxFuture<'a, Vec<Place>> {
            Box::pin(async { Vec::new() })
        }

        fn run(
            &self,
            job: JobCtx,
            request: JobRequest,
            sudo: Option<String>,
        ) -> BoxFuture<'static, Result<Outcome>> {
            Box::pin(async move { execute(&job, &Remotes::default(), request, sudo).await })
        }

        fn resume(
            &self,
            job: JobCtx,
            request: JobRequest,
            kept: Arc<Kept>,
            sudo: Option<String>,
        ) -> BoxFuture<'static, Result<Outcome>> {
            Box::pin(async move { resume(&job, &Remotes::default(), request, &kept, sudo).await })
        }
    }

    struct Quiet;

    impl Emitter for Quiet {
        fn changed(&self, _state: &JobState) {}
    }

    fn queue_on(store: &Db) -> Queue {
        let journal = DbJournal::start(store.journal_writer().expect("the writer"), || {}, || {});
        Queue::new(
            Arc::new(Local),
            Arc::new(Quiet),
            Arc::new(journal),
            Jobs::default(),
        )
    }

    fn copying(folder: &Path) -> JobStart {
        let (source, copies) = (folder.join("source"), folder.join("copies"));
        JobStart {
            request: JobRequest::Copy(transfer(&[
                (&source.join("one.txt"), &copies.join("one.txt")),
                (&source.join("many"), &copies.join("many")),
            ])),
            label: "Copying 2 items".into(),
            detail: String::new(),
            immediate: false,
        }
    }

    /// The child: runs the copy until it's killed.
    #[test]
    #[ignore = "the child of a_copy_killed_partway_resumes_to_a_whole_copy"]
    fn crash_child() {
        let Some(folder) = std::env::var_os(FOLDER).map(PathBuf::from) else {
            return;
        };
        let store = Db::open_scratch(folder.join("phyle.db")).expect("the store");
        let queue = queue_on(&store);
        let state = block_on(queue.start(copying(&folder), None)).expect("started");
        println!("started {}", state.id);
        let _ = std::io::stdout().flush();
        let deadline = Instant::now() + PATIENCE;
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The stage of the folder in `copies`, once it holds a few files.
    fn stage_with_files(copies: &Path) -> Option<PathBuf> {
        fs::read_dir(copies)
            .ok()?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with(".phyle-"))
                    && fs::read_dir(path).is_ok_and(|inner| inner.count() >= 10)
            })
    }

    #[test]
    fn a_copy_killed_partway_resumes_to_a_whole_copy() {
        let root = Scratch::new("resume-crash");
        let (source, copies) = (root.join("source"), root.join("copies"));
        fs::create_dir_all(source.join("many")).unwrap();
        fs::create_dir_all(&copies).unwrap();
        fs::write(source.join("one.txt"), b"one").unwrap();
        for at in 0..FILES {
            fs::write(
                source.join(format!("many/{at:05}.bin")),
                format!("{at:05}").repeat(3000),
            )
            .unwrap();
        }

        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "jobs::queue::resume::tests::crash::crash_child",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(FOLDER, &*root)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("the child");
        let deadline = Instant::now() + PATIENCE;
        let stage = loop {
            if let Some(stage) = stage_with_files(&copies) {
                break stage;
            }
            if Instant::now() > deadline || copies.join("many").exists() {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the copy wasn't caught partway");
            }
            std::thread::sleep(Duration::from_millis(1));
        };
        child.kill().expect("SIGKILL");
        child.wait().unwrap();

        assert!(stage.exists(), "the crash left the folder's stage");
        assert!(!copies.join("many").exists(), "nothing half-copied shows");
        let one = fs::metadata(copies.join("one.txt")).unwrap().ino();
        // A file the stage holds whole: its size and age are its source's.
        let whole = fs::read_dir(&stage)
            .unwrap()
            .flatten()
            .find_map(|entry| {
                let copy = entry.metadata().ok()?;
                let source = fs::metadata(source.join("many").join(entry.file_name())).ok()?;
                (copy.len() == source.len() && copy.modified().ok() == source.modified().ok())
                    .then(|| (entry.file_name(), copy.ino()))
            })
            .expect("a whole file in the stage");

        // The next start.
        let store = Db::open_scratch(root.join("phyle.db")).expect("the store");
        let interrupted = store.interrupted_jobs().expect("read");
        assert_eq!(interrupted.len(), 1, "{interrupted:?}");
        let id = interrupted[0].id.clone();
        let queue = queue_on(&store);
        queue.restore(interrupted);
        block_on(queue.resume_interrupted(&id, None)).expect("resumed");
        let deadline = Instant::now() + PATIENCE;
        while queue.state(&id).map(|state| state.status) != Some(JobStatus::Completed) {
            assert!(
                Instant::now() < deadline,
                "{:?}",
                queue.state(&id).map(|state| (state.status, state.error))
            );
            std::thread::sleep(Duration::from_millis(5));
        }

        assert_eq!(names(&copies), vec!["many", "one.txt"], "no stage is left");
        assert_eq!(
            fs::metadata(copies.join("one.txt")).unwrap().ino(),
            one,
            "a placed item isn't copied again"
        );
        assert_eq!(names(&copies.join("many")).len(), FILES);
        assert_eq!(
            fs::metadata(copies.join("many").join(&whole.0))
                .unwrap()
                .ino(),
            whole.1,
            "a file the stage held whole isn't copied again"
        );
        for at in [0, FILES / 2, FILES - 1] {
            let name = format!("many/{at:05}.bin");
            assert_eq!(
                fs::read(copies.join(&name)).unwrap(),
                fs::read(source.join(&name)).unwrap()
            );
        }
    }
}

#[test]
fn dismissing_removes_the_jobs_stages_on_a_remote_too() {
    let root = Scratch::new("discard-remote");
    let (local, served) = (root.join("local"), root.join("served"));
    fs::create_dir_all(&local).unwrap();
    fs::create_dir_all(served.join("Media")).unwrap();
    let from = local.join("song.flac");
    fs::write(&from, b"song").unwrap();
    fs::write(served.join("Media").join(stage_name(JOB, 0)), b"part").unwrap();
    fs::create_dir_all(served.join("Media").join(stage_name(JOB, 1)).join("inner")).unwrap();
    fs::write(
        served.join("Media").join(stage_name("copy-90", 0)),
        b"theirs",
    )
    .unwrap();
    fs::write(served.join("Media/kept.flac"), b"kept").unwrap();
    let remotes = Remotes::default();
    remotes
        .register(crate::remote::RemoteConfig {
            id: "nas".into(),
            name: "NAS".into(),
            scheme: "fs".into(),
            root: Some(text(&served)),
            options: Default::default(),
        })
        .expect("registered");
    let to = "remote://nas/Media/song.flac";
    let item = StoredItem {
        target: Some(to.into()),
        ..kept(0, &from, None)
    };

    block_on(discard(
        &remotes,
        JOB,
        JobRequest::Copy(Transfer {
            items: vec![BatchItem {
                from: text(&from),
                to: to.into(),
                overwrite: false,
                symlink_mode: Default::default(),
            }],
            max_concurrency: None,
        }),
        &Kept {
            items: vec![item],
            cursor: None,
        },
    ));

    assert_eq!(
        names(&served.join("Media")),
        vec![".phyle-copy-90-0.tmp".to_string(), "kept.flac".to_string()]
    );
}

/// Remotes with `nas`, an `fs` remote served from `served`.
fn nas_at(served: &Path) -> Remotes {
    let remotes = Remotes::default();
    remotes
        .register(crate::remote::RemoteConfig {
            id: "nas".into(),
            name: "NAS".into(),
            scheme: "fs".into(),
            root: Some(text(served)),
            options: Default::default(),
        })
        .expect("registered");
    remotes
}

fn touch(path: &Path, at: std::time::SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(at))
        .unwrap();
}

#[test]
fn a_copy_to_or_from_a_remote_placed_before_a_crash_is_done_when_its_size_and_time_match() {
    use std::time::{Duration, UNIX_EPOCH};

    let root = Scratch::new("resume-remote");
    let (local, served) = (root.join("local"), root.join("served"));
    fs::create_dir_all(&local).unwrap();
    fs::create_dir_all(&served).unwrap();
    let remotes = nas_at(&served);
    let then = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let item = |from: String, to: String| BatchItem {
        from,
        to,
        overwrite: false,
        symlink_mode: Default::default(),
    };

    // Up: a local file kept to the nanosecond, its copy to the second.
    fs::write(local.join("up.flac"), b"song").unwrap();
    touch(&local.join("up.flac"), then + Duration::from_millis(300));
    fs::write(served.join("up.flac"), b"song").unwrap();
    touch(&served.join("up.flac"), then);
    // Down: the same, the other way.
    fs::write(served.join("down.flac"), b"tune").unwrap();
    touch(&served.join("down.flac"), then);
    fs::write(local.join("down.flac"), b"tune").unwrap();
    touch(&local.join("down.flac"), then);
    // Someone else's file at the destination: another age.
    fs::write(local.join("theirs.flac"), b"mine").unwrap();
    touch(&local.join("theirs.flac"), then);
    fs::write(served.join("theirs.flac"), b"them").unwrap();
    touch(&served.join("theirs.flac"), then + Duration::from_secs(9));

    let request = JobRequest::Copy(Transfer {
        items: vec![
            item(text(&local.join("up.flac")), "remote://nas/up.flac".into()),
            item(
                "remote://nas/down.flac".into(),
                text(&local.join("down.flac")),
            ),
            item(
                text(&local.join("theirs.flac")),
                "remote://nas/theirs.flac".into(),
            ),
        ],
        max_concurrency: Some(1),
    });
    let items: Vec<StoredItem> = (0..3)
        .map(|position| {
            let names = ["up", "down", "theirs"];
            let (from, to) = match position {
                1 => (
                    "remote://nas/down.flac".to_string(),
                    text(&local.join("down.flac")),
                ),
                _ => (
                    text(&local.join(format!("{}.flac", names[position as usize]))),
                    format!("remote://nas/{}.flac", names[position as usize]),
                ),
            };
            StoredItem {
                position,
                source: from,
                target: Some(to),
                ..kept(position, &local, None)
            }
        })
        .collect();
    let job = job_for(&items);
    let kept = Kept {
        items,
        cursor: None,
    };
    let outcome = block_on(resume(&job, &remotes, request, &kept, None)).expect("resumed");

    assert_eq!(
        &statuses(&outcome)[..2],
        [ItemStatus::Completed, ItemStatus::Completed]
    );
    let Outcome::Batch { report } = &outcome else {
        unreachable!()
    };
    assert_eq!(
        report.items[2].errors[0].kind,
        ErrorKind::Exists,
        "another file at the destination runs again and is refused"
    );
    assert_eq!(
        fs::read(served.join("theirs.flac")).unwrap(),
        b"them",
        "never replaced"
    );
}
