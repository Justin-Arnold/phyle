use std::fs;

use super::any_error;
use crate::backend::scratch::Scratch;
use crate::backend::{Backend, LocalFs};
use crate::error::{Error, ErrorKind};
use crate::jobs::{JobCtx, Jobs};
use crate::model::{BatchReport, ItemReport, ItemStatus};
use crate::transfer::delete::delete_all;
use crate::transfer::report::{collate, settle};

fn statuses(batch: &BatchReport) -> Vec<(usize, ItemStatus)> {
    batch
        .items
        .iter()
        .map(|item| (item.index, item.status))
        .collect()
}

#[test]
fn a_lone_failure_keeps_its_kind_and_the_report_is_in_batch_order() {
    let batch = BatchReport::new(
        vec![
            ItemReport::error(
                1,
                "/protected".to_string(),
                Some("/target/protected".to_string()),
                Error::new(ErrorKind::Denied, "Permission denied").at("/protected"),
                false,
            ),
            ItemReport::done(0, "/source".to_string(), Some("/target/source".to_string())),
        ],
        false,
    );

    let error = settle(batch).expect_err("batch should be incomplete");
    assert_eq!(error.kind, ErrorKind::Denied);
    let batch = error.batch.expect("structured batch should be attached");
    assert_eq!(batch.items[0].index, 0);
    assert_eq!(batch.items[1].index, 1);
    assert_eq!(batch.items[1].status, ItemStatus::Failed);
}

#[test]
fn items_without_an_outcome_are_not_started() {
    let items = vec![
        ("/a".to_string(), Some("/to-a".to_string())),
        ("/b".to_string(), Some("/to-b".to_string())),
    ];
    let batch = collate(
        &items,
        vec![ItemReport::done(
            0,
            "/a".to_string(),
            Some("/to-a".to_string()),
        )],
        true,
    );

    assert!(batch.cancelled);
    assert_eq!(batch.items[0].status, ItemStatus::Completed);
    assert_eq!(batch.items[1].status, ItemStatus::NotStarted);
}

#[test]
fn a_permanent_delete_reports_each_path() {
    let root = Scratch::new("delete-results");
    let existing = root.join("existing.txt");
    let missing = root.join("missing.txt");
    fs::write(&existing, "delete me").expect("write existing");

    let job = JobCtx::detached(Jobs::default(), None);
    let (outcomes, cancelled) = delete_all(
        &job,
        vec![(1, Scratch::text(&missing)), (0, Scratch::text(&existing))],
        false,
        |path| LocalFs.delete(path),
    );
    assert!(!cancelled);
    let items = vec![
        (Scratch::text(&existing), None),
        (Scratch::text(&missing), None),
    ];
    let batch = collate(&items, outcomes, false);

    assert_eq!(batch.items[0].status, ItemStatus::Completed);
    assert_eq!(batch.items[1].status, ItemStatus::Failed);
    assert!(!batch.items[1].affected);
    assert!(!existing.exists());
}

#[test]
fn a_finished_batch_follows_the_items_and_drops_unknown_indexes() {
    let items = vec![
        ("/a".to_string(), Some("/to-a".to_string())),
        ("/b".to_string(), None),
    ];

    let batch = collate(
        &items,
        vec![
            ItemReport::done(5, "/x".to_string(), None),
            ItemReport::done(1, "/b".to_string(), None),
        ],
        false,
    );

    assert!(!batch.cancelled);
    assert_eq!(
        statuses(&batch),
        vec![(0, ItemStatus::NotStarted), (1, ItemStatus::Completed)]
    );
    assert_eq!(batch.items[0].from, "/a");
    assert_eq!(batch.items[0].to.as_deref(), Some("/to-a"));
    assert!(!batch.items[0].affected);
    assert!(batch.items[0].errors.is_empty());
}

#[test]
fn a_later_outcome_for_the_same_index_replaces_the_earlier_one() {
    let items = vec![("/a".to_string(), None)];

    let batch = collate(
        &items,
        vec![
            ItemReport::done(0, "/a".to_string(), None),
            ItemReport::error(0, "/a".to_string(), None, any_error(), false),
        ],
        false,
    );

    assert_eq!(statuses(&batch), vec![(0, ItemStatus::Failed)]);
}

#[test]
fn a_complete_batch_is_returned_as_success() {
    let batch = BatchReport::new(vec![ItemReport::done(0, "/a".to_string(), None)], false);
    let ok = settle(batch).expect("complete");
    assert_eq!(ok.items.len(), 1);

    let empty = settle(BatchReport::new(Vec::new(), false)).expect("an empty batch is complete");
    assert!(empty.items.is_empty());
}

#[test]
fn a_cancelled_batch_reports_cancellation_before_any_failure() {
    let batch = BatchReport::new(
        vec![
            ItemReport::error(
                0,
                "/a".to_string(),
                None,
                Error::new(ErrorKind::Io, "failed").at("/a"),
                false,
            ),
            ItemReport::stopped(
                1,
                "/b".to_string(),
                None,
                Error::new(ErrorKind::Cancelled, "stop").at("/b/inner"),
                true,
            ),
        ],
        true,
    );

    let error = settle(batch).expect_err("cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.message, "The file operation was cancelled.");
    assert_eq!(error.path.as_deref(), Some("/b/inner"));
    assert_eq!(error.batch.expect("batch attached").items.len(), 2);
}

#[test]
fn a_cancelled_batch_without_a_cancelled_item_has_no_path() {
    let batch = BatchReport::new(
        vec![
            ItemReport::done(0, "/a".to_string(), None),
            ItemReport::unstarted(1, "/b".to_string(), None),
        ],
        true,
    );

    let error = settle(batch).expect_err("cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.path, None);
}

#[test]
fn several_failed_items_become_a_partial_failure_naming_the_first_error() {
    let batch = BatchReport::new(
        vec![
            ItemReport::error(
                2,
                "/c".to_string(),
                None,
                Error::new(ErrorKind::Io, "third").at("/c"),
                false,
            ),
            ItemReport::error(
                0,
                "/a".to_string(),
                None,
                Error::new(ErrorKind::Denied, "first").at("/a"),
                true,
            ),
            ItemReport::done(1, "/b".to_string(), None),
        ],
        false,
    );

    let error = settle(batch).expect_err("failures");

    assert_eq!(error.kind, ErrorKind::Partial);
    assert_eq!(
        error.message,
        "2 items could not be completed. First error: first"
    );
    assert_eq!(error.path.as_deref(), Some("/a"));
    let batch = error.batch.expect("batch attached");
    assert_eq!(batch.items[0].status, ItemStatus::Partial);
}

#[test]
fn one_error_with_items_that_never_started_is_a_partial_failure_naming_it() {
    let batch = BatchReport::new(
        vec![
            ItemReport::error(
                0,
                "/a".to_string(),
                None,
                Error::new(ErrorKind::Denied, "denied").at("/a"),
                false,
            ),
            ItemReport::unstarted(1, "/b".to_string(), None),
        ],
        false,
    );

    let error = settle(batch).expect_err("incomplete");

    assert_eq!(error.kind, ErrorKind::Partial);
    assert_eq!(
        error.message,
        "2 items could not be completed. First error: denied"
    );
    assert_eq!(error.path.as_deref(), Some("/a"));
}

#[test]
fn unfinished_items_without_errors_report_only_their_count() {
    let batch = BatchReport::new(
        vec![
            ItemReport::unstarted(0, "/a".to_string(), None),
            ItemReport::unstarted(1, "/b".to_string(), None),
        ],
        false,
    );

    let error = settle(batch).expect_err("incomplete");

    assert_eq!(error.kind, ErrorKind::Partial);
    assert_eq!(error.message, "2 items could not be completed.");
    assert_eq!(error.path, None);
}
