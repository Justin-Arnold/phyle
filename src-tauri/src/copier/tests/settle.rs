use std::fs;
use std::path::Path;

use crate::backend::scratch::Scratch;
use crate::copier::plan::resolve_partly;
use crate::copier::progress::{Tally, STEP};
use crate::copier::{is_cancel, settle};
use crate::error::{Error, ErrorKind};
use crate::paths;

#[test]
fn only_the_cancelled_kind_is_a_cancellation() {
    assert!(is_cancel(&Error::new(ErrorKind::Cancelled, "anything")));
    assert!(!is_cancel(&Error::new(
        ErrorKind::Io,
        "The file operation was cancelled."
    )));
    assert!(!is_cancel(&Error::new(ErrorKind::Io, "x")));
}

#[test]
fn no_failures_settle_to_success() {
    assert!(settle(Vec::new()).is_ok());
}

#[test]
fn a_lone_failure_is_returned_unchanged() {
    let error = settle(vec![Error::new(
        ErrorKind::Denied,
        "Unable to copy file: Permission denied (os error 13)",
    )
    .at("/a")])
    .expect_err("one failure");

    assert_eq!(error.kind, ErrorKind::Denied);
    assert_eq!(
        error.message,
        "Unable to copy file: Permission denied (os error 13)"
    );
    assert_eq!(error.path.as_deref(), Some("/a"));
    assert!(error.batch.is_none());
}

#[test]
fn several_failures_become_one_partial_failure_naming_the_first() {
    let error = settle(vec![
        Error::new(ErrorKind::Io, "first message").at("/first"),
        Error::new(ErrorKind::Denied, "second").at("/second"),
        Error::new(ErrorKind::Io, "third"),
    ])
    .expect_err("three failures");

    assert_eq!(error.kind, ErrorKind::Partial);
    assert_eq!(
        error.message,
        "3 items could not be completed. First error: first message"
    );
    assert_eq!(error.path.as_deref(), Some("/first"));
}

#[test]
fn a_dangling_symlink_still_counts_as_an_existing_destination() {
    let root = Scratch::new("path-exists");
    let file = root.join("file");
    let dangling = root.join("dangling");
    fs::write(&file, "x").expect("write file");
    std::os::unix::fs::symlink(root.join("missing"), &dangling).expect("create link");

    assert!(paths::exists(&file).expect("file"));
    assert!(paths::exists(&dangling).expect("dangling link"));
    assert!(!paths::exists(&root.join("missing")).expect("missing"));
}

#[test]
fn progress_is_only_emitted_for_a_new_entry_a_large_step_or_when_forced() {
    let mut emitted = Vec::new();
    let mut tally = Tally {
        total_bytes: 4 * STEP,
        total_entries: 3,
        current_total_bytes: 2 * STEP,
        ..Tally::default()
    };

    tally.processed_bytes = STEP - 1;
    tally.current_bytes = STEP - 1;
    tally.emit(None, false, &mut |progress| emitted.push(progress));
    assert!(emitted.is_empty(), "below one step and no new entry");

    tally.processed_bytes = STEP;
    tally.emit(Some(Path::new("/a")), false, &mut |progress| {
        emitted.push(progress)
    });
    assert_eq!(emitted.len(), 1, "one full step of bytes");
    assert_eq!(emitted[0].current_path.as_deref(), Some("/a"));
    assert_eq!(tally.sent_bytes, STEP);

    tally.processed_entries = 1;
    tally.emit(None, false, &mut |progress| emitted.push(progress));
    assert_eq!(emitted.len(), 2, "a finished entry");

    tally.emit(None, true, &mut |progress| emitted.push(progress));
    assert_eq!(emitted.len(), 3, "forced");
}

#[test]
fn emitted_progress_never_reports_more_than_the_totals() {
    let mut emitted = Vec::new();
    let mut tally = Tally {
        processed_bytes: 900,
        total_bytes: 100,
        processed_entries: 9,
        total_entries: 2,
        current_bytes: 70,
        current_total_bytes: 50,
        ..Tally::default()
    };

    tally.emit(None, true, &mut |progress| emitted.push(progress));

    let progress = &emitted[0];
    assert_eq!(progress.processed_bytes, 100);
    assert_eq!(progress.total_bytes, 100);
    assert_eq!(progress.processed_entries, 2);
    assert_eq!(progress.total_entries, 2);
    assert_eq!(progress.current_bytes, 50);
    assert_eq!(progress.current_total_bytes, 50);
    assert_eq!(progress.current_path, None);
    assert_eq!(tally.sent_bytes, 900, "the raw count is remembered");
    assert_eq!(tally.sent_entries, 9);
}

#[test]
fn a_missing_destination_tail_is_kept_after_resolving_its_existing_parent() {
    let root = Scratch::new("missing-tail");
    let real = root.join("real");
    let link = root.join("link");
    fs::create_dir_all(&real).expect("create real");
    std::os::unix::fs::symlink(&real, &link).expect("create link");
    let canonical_real = fs::canonicalize(&real).expect("canonical real");

    assert_eq!(resolve_partly(&real).expect("existing"), canonical_real);
    assert_eq!(
        resolve_partly(&link.join("a/b")).expect("missing tail"),
        canonical_real.join("a/b")
    );
    assert_eq!(
        resolve_partly(Path::new("")).expect("empty path"),
        fs::canonicalize(".").expect("current folder")
    );
    assert_eq!(
        resolve_partly(Path::new("phyle-no-such-dir/x")).expect("relative"),
        fs::canonicalize(".")
            .expect("current folder")
            .join("phyle-no-such-dir/x")
    );
}
