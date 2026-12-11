use std::fs;
use std::io::Write;
use std::path::Path;

use super::{fs_remotes, transfer};
use crate::backend::scratch::Scratch;
use crate::jobs::{JobCtx, Jobs};
use crate::model::{BatchReport, ItemStatus};
use crate::transfer::copy_move::copy;

/// A zip holding `docs/` with `readme.txt` (5 bytes) and, in a folder the
/// zip only implies, `deep/notes.txt` (7 bytes).
fn docs_zip(path: &Path) {
    let file = fs::File::create(path).expect("create zip");
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::FileOptions::default();
    zip.add_directory("docs/", options).expect("add docs");
    zip.start_file("docs/readme.txt", options)
        .expect("start readme");
    zip.write_all(b"hello").expect("write readme");
    zip.start_file("docs/deep/notes.txt", options)
        .expect("start notes");
    zip.write_all(b"notes!!").expect("write notes");
    zip.finish().expect("finish zip");
}

fn completed(report: &BatchReport) -> bool {
    report
        .items
        .iter()
        .all(|item| item.status == ItemStatus::Completed)
}

#[test]
fn a_folder_copied_out_of_an_archive_to_a_remote_is_uploaded_and_counted() {
    let base = Scratch::new("archive-to-remote");
    let remote_root = base.join("remote");
    fs::create_dir_all(&remote_root).expect("remote dir");
    let archive = base.join("pack.zip");
    docs_zip(&archive);
    let remotes = fs_remotes(&remote_root);
    let job = JobCtx::detached(Jobs::default(), None);
    let from = format!("archive://{}!/docs", Scratch::text(&archive));

    let report = tauri::async_runtime::block_on(copy(
        &job,
        &remotes,
        vec![transfer(&from, "remote://test/docs")],
        None,
        None,
    ))
    .expect("copy runs");

    assert!(completed(&report), "{report:?}");
    assert_eq!(
        fs::read_to_string(remote_root.join("docs/readme.txt")).expect("readme"),
        "hello"
    );
    assert_eq!(
        fs::read_to_string(remote_root.join("docs/deep/notes.txt")).expect("notes"),
        "notes!!"
    );
    let progress = job.meter().snapshot();
    assert_eq!((progress.processed_bytes, progress.total_bytes), (12, 12));
    // docs, readme.txt, deep and notes.txt.
    assert_eq!((progress.processed_entries, progress.total_entries), (4, 4));
}

#[test]
fn a_copy_out_of_an_archive_to_a_local_folder_counts_its_bytes() {
    let base = Scratch::new("archive-copy-bytes");
    let archive = base.join("pack.zip");
    docs_zip(&archive);
    let job = JobCtx::detached(Jobs::default(), None);
    let from = format!("archive://{}!/docs", Scratch::text(&archive));
    let to = Scratch::text(&base.join("out"));

    let report = tauri::async_runtime::block_on(copy(
        &job,
        &fs_remotes(&base),
        vec![transfer(&from, &to)],
        None,
        None,
    ))
    .expect("copy runs");

    assert!(completed(&report), "{report:?}");
    assert!(base.join("out/deep/notes.txt").is_file());
    let progress = job.meter().snapshot();
    assert_eq!((progress.processed_bytes, progress.total_bytes), (12, 12));
    assert_eq!((progress.processed_entries, progress.total_entries), (1, 1));
}
