//! The stored request, and the journal written to a real store.

use std::time::Duration;

use super::*;
use crate::archive::PackOptions;
use crate::backend::scratch::Scratch;
use crate::db::{Db, ItemPhase, StoredItem};
use crate::jobs::queue::request::{Archive, Extract, Measure};

fn item(from: &str, to: &str, overwrite: bool, follow: bool) -> BatchItem {
    BatchItem {
        from: from.into(),
        to: to.into(),
        overwrite,
        symlink_mode: if follow {
            Symlinks::Follow
        } else {
            Symlinks::Preserve
        },
    }
}

fn start(request: JobRequest) -> JobStart {
    JobStart {
        request,
        label: "A job".into(),
        detail: String::new(),
        immediate: false,
    }
}

/// The row's items as the store gives them back.
fn kept(row: &JobRow) -> Vec<StoredItem> {
    row.items
        .iter()
        .map(|item| StoredItem {
            position: item.position,
            source: item.source.clone(),
            target: item.target.clone(),
            options: item.options.clone(),
            phase: ItemPhase::Pending,
            stage_ino: None,
            snapshot: None,
            error: None,
        })
        .collect()
}

/// `request` stored and rebuilt, as Debug text to compare.
fn round_trip(request: JobRequest) -> Option<String> {
    let row = row_of("job-1", &start(request), false, 7).expect("a row");
    rebuilt(row.request.as_deref().expect("a request"), &kept(&row))
        .map(|again| format!("{again:?}"))
}

#[test]
fn every_kind_that_resumes_comes_back_as_it_was() {
    let requests = [
        JobRequest::Copy(Transfer {
            items: vec![
                item("/a", "/b/a", true, false),
                item("/c", "/b/c", false, true),
            ],
            max_concurrency: Some(3),
        }),
        JobRequest::Move(Transfer {
            items: vec![item("/a", "/b/a", false, false)],
            max_concurrency: None,
        }),
        JobRequest::Delete(Delete {
            paths: vec!["/a".into(), "/c".into()],
            disposal: Disposal::Permanent,
        }),
        JobRequest::Delete(Delete {
            paths: vec!["/a".into()],
            disposal: Disposal::Trash,
        }),
        JobRequest::Restore(Restore {
            paths: vec!["/a".into()],
        }),
        JobRequest::Sync(FolderSync {
            trash: vec!["/b/old".into()],
            items: vec![item("/a/new", "/b/new", false, false)],
            max_concurrency: Some(2),
        }),
        JobRequest::Rename(Rename {
            steps: vec![RenameStep {
                from: "/f/a".into(),
                to: "/f/.phyle-rename-x-0".into(),
                item: "/f/a".into(),
            }],
        }),
    ];

    for request in requests {
        let before = format!("{request:?}");
        assert_eq!(round_trip(request), Some(before));
    }
}

#[test]
fn packing_and_extracting_are_kept_but_never_resume() {
    let pack = JobRequest::Archive(Archive {
        paths: vec!["/a".into()],
        destination: "/out.zip".into(),
        options: Some(PackOptions {
            password: Some("hunter2".into()),
            ..PackOptions::default()
        }),
        overwrite: false,
    });
    let row = row_of("archive-1", &start(pack), false, 7).expect("a row");
    let stored = row.request.clone().expect("a request");

    assert!(!stored.contains("hunter2"));
    assert!(!stored.to_lowercase().contains("password"));
    assert!(stored.contains("/out.zip"), "where its stage would be");
    assert!(rebuilt(&stored, &kept(&row)).is_none());

    let extract = JobRequest::Extract(Extract {
        paths: vec!["/a.zip".into()],
        destination_directory: "/out".into(),
    });
    assert_eq!(round_trip(extract), None);
}

#[test]
fn measuring_has_no_row() {
    let measure = JobRequest::Measure(Measure {
        paths: vec!["/a".into()],
    });
    assert_eq!(row_of("measure-1", &start(measure), false, 7), None);
}

#[test]
fn a_row_another_version_wrote_never_resumes() {
    let items = [StoredItem {
        position: 0,
        source: "/a".into(),
        target: None,
        options: None,
        phase: ItemPhase::Pending,
        stage_ino: None,
        snapshot: None,
        error: None,
    }];
    assert!(rebuilt(r#"{"v":2,"kind":"restore"}"#, &items).is_none());
    assert!(rebuilt("not json", &items).is_none());
    assert!(rebuilt(r#"{"v":1,"kind":"restore"}"#, &items).is_some());
}

/// A store in its own folder, and a journal writing to it.
fn journal_in(scratch: &Scratch) -> (Db, DbJournal) {
    let store = Db::open_scratch(scratch.join("phyle.db")).expect("open the store");
    let journal = DbJournal::start(
        store.journal_writer().expect("open the writer"),
        || {},
        || {},
    );
    (store, journal)
}

fn copy_row(id: &str, from: &str) -> JobRow {
    let request = JobRequest::Copy(Transfer {
        items: vec![item(from, "/b/a", false, false)],
        max_concurrency: None,
    });
    row_of(id, &start(request), false, 7).expect("a row")
}

#[test]
fn a_row_written_is_in_the_store_when_the_write_returns() {
    let scratch = Scratch::new("journal-begin");
    let (store, journal) = journal_in(&scratch);

    assert!(journal.write(Note::Begin(copy_row("copy-1", "remote://srv/a?token=1"))));

    let log = store.journal_list(5).expect("list").entries;
    assert_eq!(log[0].id, "copy-1");
    assert_eq!(log[0].status, "queued");
}

#[test]
fn clearing_sees_earlier_completions_and_keeps_a_requeued_job_until_it_finishes() {
    let scratch = Scratch::new("journal-order");
    let (store, journal) = journal_in(&scratch);
    let retry = copy_row("retry", "/a");
    let items = retry.items.clone();
    assert!(journal.write(Note::Begin(retry)));
    assert!(journal.write(Note::Begin(copy_row("done", "/b"))));
    let complete = |id: &str| Note::Status {
        id: id.into(),
        status: JobStatus::Completed,
        error: None,
        follow_up: JobFollowUp::None,
    };

    journal.note(Note::Status {
        id: "retry".into(),
        status: JobStatus::Failed,
        error: Some("Access denied".into()),
        follow_up: JobFollowUp::Retry,
    });
    journal.note(Note::Requeued {
        id: "retry".into(),
        items,
    });
    journal.note(complete("done"));
    assert!(journal.flush());
    let page = store.journal_clear(120).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert_eq!(page.entries[0].id, "retry");
    assert_eq!(page.entries[0].status, "queued");
    assert!(!page.can_clear);

    journal.note(complete("retry"));
    assert!(journal.flush());
    assert!(store.journal_list(120).unwrap().can_clear);
    assert!(store.journal_clear(120).unwrap().entries.is_empty());
    assert!(journal.finish(Duration::from_secs(5)));
}

#[test]
fn shutdown_reports_a_failed_journal_write() {
    let scratch = Scratch::new("journal-failed");
    let (_store, journal) = journal_in(&scratch);
    rusqlite::Connection::open(scratch.join("phyle.db"))
        .unwrap()
        .execute_batch("DROP TABLE journal_items;")
        .unwrap();
    assert!(!journal.write(Note::Begin(copy_row("copy-1", "/a"))));
    assert!(!journal.finish(Duration::from_secs(5)));
}

#[test]
fn shutdown_writes_notes_and_a_finished_job_keeps_its_last_progress() {
    let scratch = Scratch::new("journal-notes");
    let (store, journal) = journal_in(&scratch);
    assert!(journal.write(Note::Begin(copy_row("copy-1", "/a"))));

    journal.note(Note::Status {
        id: "copy-1".into(),
        status: JobStatus::Running,
        error: None,
        follow_up: JobFollowUp::None,
    });
    for done in 1..=50_u64 {
        journal.note(Note::Progress {
            id: "copy-1".into(),
            progress: serde_json::json!({ "processedBytes": done }),
        });
    }
    journal.note(Note::Status {
        id: "copy-1".into(),
        status: JobStatus::Completed,
        error: None,
        follow_up: JobFollowUp::None,
    });
    assert!(journal.finish(Duration::from_secs(5)));

    let entry = &store.journal_list(1).expect("list").entries[0];
    assert_eq!(entry.status, "completed");
    assert_eq!(entry.progress["processedBytes"], 50);
    assert!(entry.finished_at.is_some());
}

#[test]
fn a_note_that_cant_wait_is_written_within_a_moment_without_a_flush() {
    let scratch = Scratch::new("journal-soon");
    let (store, journal) = journal_in(&scratch);
    assert!(journal.write(Note::Begin(copy_row("copy-1", "/a"))));

    journal.note(Note::Status {
        id: "copy-1".into(),
        status: JobStatus::Paused,
        error: None,
        follow_up: JobFollowUp::None,
    });

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if store.journal_list(1).expect("list").entries[0].status == "paused" {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "never written");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_syncs_copies_sit_after_its_trash_and_are_found_by_their_paths() {
    let sync = JobRequest::Sync(FolderSync {
        trash: vec!["/b/old".into(), "/b/older".into()],
        items: vec![
            item("/a/one", "/b/one", false, false),
            item("/a/two", "/b/two", false, false),
        ],
        max_concurrency: None,
    });
    let positions = positions(&sync);

    assert_eq!(positions.of("/b/older", None), Some(1));
    assert_eq!(positions.of("/a/two", Some("/b/two")), Some(3));
    // The copy left out when its trash failed doesn't move the others.
    assert_eq!(positions.of("/a/one", Some("/b/one")), Some(2));
    assert_eq!(positions.of("/a/two", None), None);

    let job = crate::jobs::JobCtx::detached(crate::jobs::Jobs::default(), Some("sync-1a-4".into()))
        .with_positions(std::sync::Arc::new(positions));
    assert_eq!(
        job.stage_name("/a/two", "/b/two").as_deref(),
        Some(".phyle-sync-1a-4-3.tmp")
    );
    assert_eq!(
        job.stage_prefix("/a/two", "/b/two").as_deref(),
        Some(".phyle-sync-1a-4-3.")
    );
    assert_eq!(job.stage_name("/a/new", "/b/new"), None);
}

#[test]
fn a_retrys_items_keep_their_places_in_the_job() {
    let original = JobRequest::Copy(Transfer {
        items: vec![
            item("/a", "/b/a", false, false),
            item("/c", "/b/c", false, false),
            item("/d", "/b/d", false, false),
        ],
        max_concurrency: None,
    });
    let again = JobRequest::Copy(Transfer {
        items: vec![item("/d", "/b/d", false, false)],
        max_concurrency: None,
    });

    assert_eq!(positions(&original).of("/d", Some("/b/d")), Some(2));
    let items = items_at(&original, &again);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].position, 2);
}
