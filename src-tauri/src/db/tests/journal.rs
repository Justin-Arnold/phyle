//! The job journal: what the queue writes, what the Log lists, how a
//! reopened store settles the jobs left unfinished, and moving a file from
//! the interface's journal to the backend's.

use std::fs;

use rusqlite::Connection;

use super::{count_rows, fresh, job, raw, reopen, status_of, user_version, write_job, Scratch};
use crate::db::journal::KEPT_FINISHED;
use crate::db::migrate::UPGRADES;
use crate::db::{Db, ItemPhase, ItemRow, JobFollowUp, JournalKind, LogLine};
use crate::error::{Error, ErrorKind};

fn line(label: &str) -> LogLine {
    LogLine {
        operation: "rename".to_string(),
        label: label.to_string(),
        detail: String::new(),
        path: Some("/tmp/renamed".to_string()),
        failed: false,
    }
}

fn finished_at(store: &Db, id: &str) -> Option<i64> {
    raw(store)
        .query_row(
            "SELECT finished_at FROM journal WHERE id = ?1",
            [id],
            |row| row.get(0),
        )
        .expect("read the finish time")
}

fn item_count(store: &Db, id: &str) -> i64 {
    raw(store)
        .query_row(
            "SELECT COUNT(*) FROM journal_items WHERE job_id = ?1",
            [id],
            |row| row.get(0),
        )
        .expect("count items")
}

#[test]
fn a_reopened_store_interrupts_unfinished_jobs_and_cancels_cancelling_ones() {
    let scratch = Scratch::new("journal-reconcile");
    {
        let store = fresh(&scratch);
        for (id, status) in [
            ("copy-queued", "queued"),
            ("copy-running", "running"),
            ("copy-paused", "paused"),
            ("copy-cancelling", "cancelling"),
            ("copy-done", "completed"),
        ] {
            write_job(&store, id, status);
        }
    }

    let store = fresh(&scratch);

    for id in ["copy-queued", "copy-running", "copy-paused"] {
        assert_eq!(
            status_of(&store, id).as_deref(),
            Some("interrupted"),
            "{id}"
        );
        assert!(finished_at(&store, id).is_some(), "{id} counts as finished");
    }
    assert_eq!(
        status_of(&store, "copy-cancelling").as_deref(),
        Some("cancelled")
    );
    assert_eq!(status_of(&store, "copy-done").as_deref(), Some("completed"));

    let interrupted = store.interrupted_jobs().expect("list interrupted jobs");
    let ids: Vec<&str> = interrupted.iter().map(|job| job.id.as_str()).collect();
    assert_eq!(ids, ["copy-paused", "copy-queued", "copy-running"]);
    assert_eq!(interrupted[0].items.len(), 2, "with their items");
    assert_eq!(interrupted[0].items[1].source, "/tmp/source/two");
    assert_eq!(
        interrupted[0].request.as_deref(),
        Some(r#"{"v":1,"kind":"copy"}"#)
    );

    let stranded = store.stranded_jobs().expect("list stranded jobs");
    assert_eq!(stranded.len(), 1);
    assert_eq!(stranded[0].id, "copy-cancelling");
    assert_eq!(stranded[0].items.len(), 2, "kept to find its stages");
    assert_eq!(item_count(&store, "copy-done"), 0);
}

#[test]
fn finishing_a_job_forgets_its_items_and_a_retry_writes_them_again() {
    let scratch = Scratch::new("journal-retry");
    let store = fresh(&scratch);
    write_job(&store, "copy-retry", "running");
    let mut writer = store.journal_writer().expect("writer");

    writer
        .write(|batch| {
            batch.set_status(
                "copy-retry",
                "failed",
                Some("Disk full"),
                JobFollowUp::Retry,
                300,
            )
        })
        .expect("fail the job");
    assert_eq!(item_count(&store, "copy-retry"), 0);
    assert_eq!(finished_at(&store, "copy-retry"), Some(300));

    writer
        .write(|batch| {
            batch.set_status("copy-retry", "queued", None, JobFollowUp::None, 400)?;
            batch.add_items(
                "copy-retry",
                &[ItemRow {
                    position: 1,
                    source: "/tmp/source/two".into(),
                    target: Some("/tmp/destination/two".into()),
                    options: None,
                }],
            )
        })
        .expect("queue it again");

    assert_eq!(status_of(&store, "copy-retry").as_deref(), Some("queued"));
    assert_eq!(finished_at(&store, "copy-retry"), None);
    assert_eq!(item_count(&store, "copy-retry"), 1);
}

#[test]
fn how_far_each_item_got_comes_back_with_the_interrupted_job() {
    let scratch = Scratch::new("journal-phases");
    {
        let store = fresh(&scratch);
        write_job(&store, "move-phases", "running");
        let mut writer = store.journal_writer().expect("writer");
        writer
            .write(|batch| {
                batch.item_phases("move-phases", &[(0, ItemPhase::Done, None)])?;
                batch.placing("move-phases", 1, 4242, r#"{"len":5}"#)?;
                batch.cursor("move-phases", r#"{"step":3}"#)
            })
            .expect("write phases");
    }

    let store = reopen(&scratch);
    let jobs = store.interrupted_jobs().expect("list interrupted jobs");

    let items = &jobs[0].items;
    assert_eq!(items[0].phase, ItemPhase::Done);
    assert_eq!(items[1].phase, ItemPhase::Placing);
    assert_eq!(items[1].stage_ino, Some(4242));
    assert_eq!(items[1].snapshot.as_deref(), Some(r#"{"len":5}"#));
    assert_eq!(jobs[0].cursor.as_deref(), Some(r#"{"step":3}"#));
}

#[test]
fn dismissing_an_interrupted_job_keeps_it_in_the_log_only() {
    let scratch = Scratch::new("journal-dismiss");
    drop({
        let store = fresh(&scratch);
        write_job(&store, "copy-gone", "running");
        store
    });
    let store = reopen(&scratch);
    let mut writer = store.journal_writer().expect("writer");

    writer
        .write(|batch| batch.dismiss("copy-gone", 500))
        .expect("dismiss");

    assert!(store.interrupted_jobs().expect("list").is_empty());
    assert_eq!(item_count(&store, "copy-gone"), 0);
    let log = store.journal_list(10).expect("list the log").entries;
    assert_eq!(log[0].id, "copy-gone");
    assert_eq!(log[0].status, "interrupted");
}

#[test]
fn pruning_keeps_the_newest_finished_and_every_undismissed_interrupted_job() {
    let scratch = Scratch::new("journal-prune");
    drop({
        let store = fresh(&scratch);
        write_job(&store, "copy-cut-short", "running");
        store
    });
    let store = reopen(&scratch);
    let mut writer = store.journal_writer().expect("writer");

    writer
        .write(|batch| {
            for index in 0..KEPT_FINISHED + 5 {
                let id = format!("copy-{index}");
                batch.insert_job(&job(&id))?;
                batch.set_status(&id, "completed", None, JobFollowUp::None, 1_000 + index)?;
            }
            Ok(())
        })
        .expect("write many finished jobs");
    writer
        .write(|batch| batch.insert_job(&job("copy-last")))
        .expect("queue another job");

    assert_eq!(
        count_rows(&store, "journal"),
        KEPT_FINISHED + 2,
        "the newest finished, the interrupted one and the queued one"
    );
    assert_eq!(status_of(&store, "copy-0"), None, "the oldest went");
    assert_eq!(
        status_of(&store, "copy-cut-short").as_deref(),
        Some("interrupted")
    );
}

#[test]
fn clearing_checks_the_entire_journal_and_keeps_only_work_we_still_need() {
    let scratch = Scratch::new("journal-clear");
    let store = fresh(&scratch);
    let mut writer = store.journal_writer().unwrap();
    writer
        .write(|batch| {
            for i in 0..180 {
                batch.log_line(line("Renamed"), i)?;
            }
            batch.log_line(
                LogLine {
                    failed: true,
                    ..line("Couldn't rename")
                },
                181,
            )?;
            Ok(())
        })
        .unwrap();
    for status in [
        "queued",
        "running",
        "pausing",
        "paused",
        "cancelling",
        "completed",
        "cancelled",
        "failed",
        "interrupted",
    ] {
        write_job(&store, status, status);
    }
    write_job(&store, "dismissed", "interrupted");
    writer
        .write(|batch| {
            batch.dismiss("dismissed", 201)?;
            batch.unresumable("interrupted")?;
            batch.insert_job(&job("retry"))?;
            batch.set_status("retry", "failed", None, JobFollowUp::Retry, 300)
        })
        .unwrap();

    // Even when only the protected failure fits, older history enables Clear.
    let before = store.journal_list(1).unwrap();
    assert_eq!(before.entries[0].id, "retry");
    assert!(before.can_clear);
    let page = store.journal_clear(1).unwrap();
    assert_eq!(page.entries.len(), 1);
    assert!(!page.can_clear);
    for id in [
        "queued",
        "running",
        "pausing",
        "paused",
        "cancelling",
        "interrupted",
    ] {
        assert_eq!(status_of(&store, id).as_deref(), Some(id));
        assert_eq!(item_count(&store, id), 2);
    }
    assert_eq!(store.journal_clear(120).unwrap().entries.len(), 7);
    assert_eq!(count_rows(&store, "journal"), 7);
    writer.write(|batch| batch.dismiss("retry", 301)).unwrap();
    assert!(store.journal_list(1).unwrap().can_clear);
    store.journal_clear(120).unwrap();
    assert_eq!(status_of(&store, "retry"), None);
}

#[test]
fn pruning_on_restart_keeps_cleanup_and_interruptions_but_releases_old_failures() {
    let scratch = Scratch::new("journal-keep-cleanup");
    {
        let store = fresh(&scratch);
        write_job(&store, "cleanup", "cancelling");
        write_job(&store, "resume", "running");
        let mut writer = store.journal_writer().unwrap();
        writer
            .write(|batch| {
                batch.insert_job(&job("retry"))?;
                batch.set_status("retry", "failed", None, JobFollowUp::Retry, 300)?;
                for i in 0..=KEPT_FINISHED {
                    batch.log_line(line("Renamed"), 400 + i)?;
                }
                Ok(())
            })
            .unwrap();
        assert_eq!(count_rows(&store, "journal"), KEPT_FINISHED + 3);
        assert!(status_of(&store, "retry").is_some());
    }

    let store = reopen(&scratch);
    assert_eq!(status_of(&store, "retry"), None);
    assert_eq!(count_rows(&store, "journal"), KEPT_FINISHED + 2);
    store.journal_log(line("Another rename")).unwrap();
    let page = store.journal_clear(120).unwrap();
    assert_eq!(page.entries.len(), 2);
    assert!(!page.can_clear);
    assert_eq!(store.stranded_jobs().unwrap()[0].items.len(), 2);
    assert_eq!(store.interrupted_jobs().unwrap()[0].items.len(), 2);
    store
        .journal_writer()
        .unwrap()
        .write(|batch| batch.forget_items("cleanup"))
        .unwrap();
    assert!(store.journal_list(120).unwrap().can_clear);
    assert_eq!(store.journal_clear(120).unwrap().entries[0].id, "resume");
    assert_eq!(status_of(&store, "cleanup"), None);
    drop(store);
    assert_eq!(
        reopen(&scratch).interrupted_jobs().unwrap()[0].items.len(),
        2
    );
}

#[test]
fn dismissing_a_cancelled_job_does_not_release_items_before_cleanup_finishes() {
    let scratch = Scratch::new("journal-resume-cleanup");
    let store = fresh(&scratch);
    let mut writer = store.journal_writer().unwrap();
    writer
        .write(|batch| {
            batch.insert_job(&job("resumed"))?;
            batch.set_status("resumed", "cancelled", None, JobFollowUp::Cleanup, 200)?;
            batch.dismiss("resumed", 300)
        })
        .unwrap();
    assert!(!store.journal_clear(120).unwrap().can_clear);
    assert_eq!(store.stranded_jobs().unwrap()[0].items.len(), 2);
    writer.write(|batch| batch.forget_items("resumed")).unwrap();
    assert!(store.journal_list(120).unwrap().can_clear);
    assert!(store.journal_clear(120).unwrap().entries.is_empty());
}

#[test]
fn a_failed_clear_rolls_back_all_removals() {
    let scratch = Scratch::new("journal-clear-rollback");
    let store = fresh(&scratch);
    write_job(&store, "completed", "completed");
    write_job(&store, "running", "running");
    raw(&store)
        .execute_batch(
            "CREATE TRIGGER fail_clear AFTER DELETE ON journal
             BEGIN SELECT RAISE(FAIL, 'store failure'); END;",
        )
        .unwrap();
    assert!(store.journal_clear(120).is_err());
    assert_eq!(count_rows(&store, "journal"), 2);
    assert_eq!(item_count(&store, "running"), 2);
}

#[test]
fn the_log_lists_jobs_and_lines_newest_first() {
    let scratch = Scratch::new("journal-log");
    let store = fresh(&scratch);
    write_job(&store, "copy-first", "completed");

    let logged = store
        .journal_log(line("Renamed notes.txt"))
        .expect("log a line");

    assert_eq!(logged.kind, JournalKind::Log);
    assert_eq!(logged.status, "completed");
    assert_eq!(logged.path.as_deref(), Some("/tmp/renamed"));
    let log = store.journal_list(10).expect("list the log").entries;
    let ids: Vec<&str> = log.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(ids, [logged.id.as_str(), "copy-first"]);
    assert_eq!(log[1].kind, JournalKind::Job);
    assert_eq!(store.journal_list(1).expect("list one").entries.len(), 1);
}

#[test]
fn lines_the_interface_logs_are_refused_when_they_look_like_credentials() {
    let scratch = Scratch::new("journal-log-refused");
    let store = fresh(&scratch);

    for refused in [
        line("Bearer abc"),
        LogLine {
            path: Some("https://user:pass@example.test/file".into()),
            ..line("Renamed file")
        },
        LogLine {
            operation: "bad op!".into(),
            ..line("Renamed file")
        },
        line(""),
    ] {
        let error: Error = store
            .journal_log(refused.clone())
            .expect_err("the line should be refused");
        assert_eq!(error.kind, ErrorKind::InvalidInput, "{refused:?}");
    }
    assert_eq!(count_rows(&store, "journal"), 0);
}

#[test]
fn what_the_queue_writes_is_fitted_rather_than_refused() {
    let scratch = Scratch::new("journal-fitted");
    {
        let store = fresh(&scratch);
        let mut writer = store.journal_writer().expect("writer");
        let mut row = job("copy-fitted");
        row.label = "Basic Income.pdf".to_string();
        row.detail = "x".repeat(10_000);
        row.items[0].source = "remote://srv/a?token=1".to_string();

        writer
            .write(|batch| batch.insert_job(&row))
            .expect("write the job");

        let log = store.journal_list(1).expect("list the log").entries;
        assert_eq!(log[0].label, "copy", "the operation stands in");
        assert_eq!(log[0].detail.len(), 4096);
    }

    let reopened = fresh(&scratch);
    let jobs = reopened.interrupted_jobs().expect("list interrupted");
    assert_eq!(jobs[0].items[0].source, "remote://srv/a?token=1");
}

#[test]
fn a_batch_that_fails_writes_nothing() {
    let scratch = Scratch::new("journal-rollback");
    let store = fresh(&scratch);
    let mut writer = store.journal_writer().expect("writer");

    let result: crate::error::Result<()> = writer.write(|batch| {
        batch.insert_job(&job("copy-undone"))?;
        Err(Error::new(ErrorKind::Db, "stop here"))
    });

    assert!(result.is_err());
    assert_eq!(status_of(&store, "copy-undone"), None);
    assert_eq!(count_rows(&store, "journal_items"), 0);
}

#[test]
fn a_tag_moved_in_a_batch_moves_in_memory_once_committed() {
    let scratch = Scratch::new("journal-tags");
    let store = fresh(&scratch);
    store
        .set_tag("/tmp/source/one".into(), Some("red".into()))
        .expect("tag");
    let mut writer = store.journal_writer().expect("writer");

    writer
        .write(|batch| {
            batch.move_tags(&[(
                "/tmp/source/one".to_string(),
                "/tmp/destination/one".to_string(),
            )])
        })
        .expect("move the tag");

    let tags = store.tags();
    assert_eq!(
        tags.get("/tmp/destination/one").map(String::as_str),
        Some("red")
    );
    assert!(!tags.contains_key("/tmp/source/one"));
    assert_eq!(writer.tag_moves(), 1);
}

#[test]
fn names_swapped_in_one_batch_keep_their_own_tags() {
    let scratch = Scratch::new("journal-tags-swap");
    let store = fresh(&scratch);
    store
        .set_tag("/tmp/a".into(), Some("red".into()))
        .expect("tag a");
    store
        .set_tag("/tmp/b".into(), Some("blue".into()))
        .expect("tag b");
    store
        .set_tag("/tmp/c".into(), Some("green".into()))
        .expect("tag c");
    let mut writer = store.journal_writer().expect("writer");
    let swap = [
        ("/tmp/a".to_string(), "/tmp/b".to_string()),
        ("/tmp/b".to_string(), "/tmp/a".to_string()),
        ("/tmp/untagged".to_string(), "/tmp/c".to_string()),
    ];

    writer
        .write(|batch| batch.move_tags(&swap))
        .expect("move the tags");

    let stored = crate::db::tags::load(&raw(&store)).expect("read the tags table");
    for tags in [store.tags(), stored] {
        assert_eq!(tags.get("/tmp/a").map(String::as_str), Some("blue"));
        assert_eq!(tags.get("/tmp/b").map(String::as_str), Some("red"));
        assert_eq!(
            tags.get("/tmp/c").map(String::as_str),
            Some("green"),
            "an untagged item leaves the tag where it goes alone"
        );
    }
}

/// Writes a file as the interface's journal left it, at version 1.
fn write_v1_file(path: &std::path::Path) {
    fs::create_dir_all(path.parent().expect("folder")).expect("make the folder");
    let conn = Connection::open(path).expect("create the file");
    conn.execute_batch(UPGRADES[0]).expect("make the V1 tables");
    conn.execute_batch(
        r#"PRAGMA user_version = 1;
        INSERT INTO meta (key, value) VALUES ('ui:settings', '{}');
        INSERT INTO journal VALUES
          ('copy-old', 'copy', 'Copy 2 items', '', 'completed', '{"kind":"queue"}', 'null', 1, 2, 2),
          ('copy-pending', 'copy', 'Copy 1 item', '', 'pending', '{"kind":"queue"}', 'null', 3, 4, NULL),
          ('move-live', 'move', 'Move 1 item', '', 'running', '{"kind":"queue"}', 'null', 5, 6, NULL),
          ('log-1', 'rename', 'Renamed a', '', 'completed', '{"kind":"log","path":"/tmp/a"}', 'null', 7, 8, 8);"#,
    )
    .expect("write V1 entries");
}

#[test]
fn a_file_from_the_interfaces_journal_moves_to_the_backends() {
    let scratch = Scratch::new("journal-v1");
    write_v1_file(&scratch.file);

    let store = fresh(&scratch);

    assert_eq!(user_version(&store), crate::db::migrate::CURRENT as i64);
    let log = store.journal_list(10).expect("list the log").entries;
    let find = |id: &str| log.iter().find(|entry| entry.id == id).expect("entry");
    assert_eq!(find("copy-old").kind, JournalKind::Job);
    assert_eq!(find("copy-old").status, "completed");
    assert_eq!(find("copy-pending").status, "interrupted");
    assert_eq!(find("copy-pending").finished_at, Some(4));
    assert_eq!(find("move-live").status, "interrupted");
    assert_eq!(find("log-1").kind, JournalKind::Log);
    assert_eq!(find("log-1").path.as_deref(), Some("/tmp/a"));
    let interrupted = store.interrupted_jobs().expect("list interrupted");
    assert_eq!(interrupted.len(), 2);
    assert!(
        interrupted.iter().all(|job| job.request.is_none()),
        "they can't resume"
    );
}
