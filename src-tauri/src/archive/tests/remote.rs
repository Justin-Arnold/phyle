//! Packing and unpacking remote items as a job: each part, the download,
//! the packing or unpacking and the upload, shows its own progress.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use crate::archive::task;
use crate::backend::scratch::Scratch;
use crate::jobs::{Control, Ended, JobCtx, Meter, Phase, Sink};
use crate::remote::{RemoteConfig, Remotes};

/// Notes the job's bytes, done and in all, each time its phase changes.
struct Phases {
    meter: Arc<Meter>,
    heard: Mutex<Vec<(Phase, u64, u64)>>,
}

impl Sink for Phases {
    fn progressed(&self, _id: &str) {}

    fn phase(&self, _id: &str, phase: Phase) {
        let progress = self.meter.snapshot();
        self.heard
            .lock()
            .unwrap()
            .push((phase, progress.processed_bytes, progress.total_bytes));
    }

    fn item(&self, _id: &str, _ended: Ended<'_>) {}

    fn placing(&self, _id: &str, _position: u32, _stage_ino: u64, _snapshot: String) -> bool {
        true
    }

    fn cursor(&self, _id: &str, _cursor: String) -> bool {
        true
    }
}

/// Remotes with one `fs` remote, `test`, rooted at `root`.
fn fs_remotes(root: &Scratch) -> Remotes {
    let remotes = Remotes::default();
    remotes
        .register(RemoteConfig {
            id: "test".to_string(),
            name: "Test".to_string(),
            scheme: "fs".to_string(),
            root: Some(Scratch::text(root)),
            options: HashMap::new(),
        })
        .expect("register the remote");
    remotes
}

/// A job as the queue runs it, and what it tells about its phases.
fn heard_job() -> (JobCtx, Arc<Phases>) {
    let meter = Arc::new(Meter::default());
    let phases = Arc::new(Phases {
        meter: meter.clone(),
        heard: Mutex::new(Vec::new()),
    });
    let job = JobCtx::queued(
        "archive-1".to_string(),
        Arc::new(Control::default()),
        meter,
        phases.clone(),
    );
    (job, phases)
}

#[test]
fn packing_a_remote_folder_shows_the_download_the_packing_and_the_upload_each_from_zero() {
    let root = Scratch::new("remote-pack");
    std::fs::create_dir(root.join("photos")).expect("create the folder");
    std::fs::write(root.join("photos").join("a.txt"), "a".repeat(300)).expect("write a");
    std::fs::write(root.join("photos").join("b.txt"), "b".repeat(700)).expect("write b");
    let remotes = fs_remotes(&root);
    let (job, phases) = heard_job();

    tauri::async_runtime::block_on(task::create(
        &job,
        &remotes,
        vec!["remote://test/photos".to_string()],
        "remote://test/photos.zip".to_string(),
        None,
        false,
        None,
    ))
    .expect("pack the remote folder");

    let archive = std::fs::metadata(root.join("photos.zip"))
        .expect("the archive was uploaded")
        .len();
    assert_eq!(
        *phases.heard.lock().unwrap(),
        [
            // The download is counted first.
            (Phase::Counting, 0, 0),
            (Phase::Working, 0, 1_000),
            // Packing measures its sources from zero.
            (Phase::Counting, 0, 0),
            (Phase::Working, 0, 0),
            // The upload is the archive alone.
            (Phase::Counting, 0, 0),
            (Phase::Working, 0, archive),
        ]
    );
    let done = job.meter().snapshot();
    assert_eq!((done.processed_bytes, done.total_bytes), (archive, archive));
}

#[test]
fn unpacking_a_remote_archive_counts_the_upload_from_zero() {
    let root = Scratch::new("remote-unpack");
    let source = Scratch::new("remote-unpack-source");
    std::fs::write(source.join("note.txt"), "n".repeat(400)).expect("write the note");
    crate::archive::pack(
        &[Scratch::text(&source.join("note.txt"))],
        &Scratch::text(&root.join("bundle.zip")),
        false,
        &crate::archive::PackOptions::default(),
        |_| {},
        || false,
    )
    .expect("make the archive");
    let archive = std::fs::metadata(root.join("bundle.zip"))
        .expect("stat")
        .len();
    let remotes = fs_remotes(&root);
    let (job, phases) = heard_job();

    let folders = tauri::async_runtime::block_on(task::extract(
        &job,
        &remotes,
        vec!["remote://test/bundle.zip".to_string()],
        "remote://test".to_string(),
        None,
    ))
    .expect("unpack the remote archive");

    assert_eq!(folders, ["remote://test/bundle"]);
    assert_eq!(
        std::fs::read_to_string(root.join("bundle").join("note.txt")).expect("unpacked"),
        "n".repeat(400)
    );
    assert_eq!(
        *phases.heard.lock().unwrap(),
        [
            (Phase::Counting, 0, 0),
            (Phase::Working, 0, archive),
            // The folder and its note.
            (Phase::Counting, 0, 0),
            (Phase::Working, 0, 400),
        ]
    );
    let done = job.meter().snapshot();
    assert_eq!((done.processed_bytes, done.total_bytes), (400, 400));
}
