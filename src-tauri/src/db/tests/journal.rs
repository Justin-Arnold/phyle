//! The job journal: what it accepts, what a restart does to it, and what it
//! keeps.

use std::sync::Arc;

use serde_json::Value;

use super::{fresh, job, open, MemoryKeyring, Scratch};
use crate::db::journal::{JSON_MAX, KEPT_FINISHED};
use crate::error::ErrorKind;

#[test]
fn unfinished_jobs_are_marked_interrupted_when_the_store_reopens() {
    let scratch = Scratch::new("operation-journal-reconcile");
    let keyring = Arc::new(MemoryKeyring::default());
    let store = open(&scratch, keyring.clone());
    let in_flight = ["running", "pausing", "paused", "cancelling"];

    for (index, status) in in_flight.iter().enumerate() {
        let mut update = job(&format!("job-{index}"), status);
        update.payload = serde_json::json!({
            "sources": [format!("/tmp/source-{index}")],
            "destination": "/tmp/destination"
        });
        store
            .put_journal_entry(update)
            .expect("in-flight journal entry should save");
    }

    let completed = job("job-completed", "completed");
    store
        .put_journal_entry(completed.clone())
        .expect("completed journal entry should save");
    drop(store);

    let reopened = open(&scratch, keyring);
    let entries = reopened.journal().expect("journal should reload");
    assert_eq!(entries.len(), 5);

    for index in 0..in_flight.len() {
        let entry = entries
            .iter()
            .find(|entry| entry.id == format!("job-{index}"))
            .expect("reconciled journal entry");
        assert_eq!(entry.status, "interrupted");
        assert!(entry.finished_at.is_some());
        assert_eq!(
            entry.payload["sources"][0],
            Value::String(format!("/tmp/source-{index}"))
        );
        assert_eq!(entry.progress["processedBytes"], Value::from(10));
    }

    let completed_entry = entries
        .iter()
        .find(|entry| entry.id == "job-completed")
        .expect("completed entry should persist");
    assert_eq!(completed_entry.status, "completed");
    assert_eq!(completed_entry.payload, completed.payload);
}

#[test]
fn only_the_oldest_finished_entries_are_pruned() {
    let scratch = Scratch::new("operation-journal-prune");
    let store = fresh(&scratch);
    store
        .put_journal_entry(job("active-job", "queued"))
        .expect("active entry should save");

    for index in 0..205_i64 {
        let mut update = job(&format!("finished-{index:03}"), "completed");
        let time = index + 1;
        update.created_at = Some(time);
        update.updated_at = Some(time);
        update.finished_at = Some(time);
        store
            .put_journal_entry(update)
            .expect("finished entry should save");
    }

    let entries = store.journal().expect("journal should list");
    assert_eq!(
        entries
            .iter()
            .filter(|entry| entry.finished_at.is_some())
            .count(),
        KEPT_FINISHED as usize
    );
    assert!(entries.iter().any(|entry| entry.id == "active-job"));
    assert!(!entries.iter().any(|entry| entry.id == "finished-000"));
    assert!(!entries.iter().any(|entry| entry.id == "finished-004"));
    assert!(entries.iter().any(|entry| entry.id == "finished-005"));
    assert!(entries.iter().any(|entry| entry.id == "finished-204"));
}

#[test]
fn invalid_or_credential_bearing_updates_are_refused() {
    let scratch = Scratch::new("operation-journal-validation");
    let store = fresh(&scratch);
    let refused = |update| {
        store
            .put_journal_entry(update)
            .expect_err("the update should be refused")
            .kind
    };

    let mut invalid = job("bad/id", "running");
    assert_eq!(refused(invalid.clone()), ErrorKind::InvalidInput);

    invalid.id = "valid-id".to_string();
    invalid.status = "unknown".to_string();
    assert_eq!(refused(invalid), ErrorKind::InvalidInput);

    let mut credential_payload = job("credential-payload", "running");
    credential_payload.payload = serde_json::json!({
        "request": { "credentials": { "clientSecret": "test-only-value" } }
    });
    assert_eq!(refused(credential_payload), ErrorKind::InvalidInput);

    let mut authorization_value = job("credential-value", "running");
    authorization_value.progress = Value::String("Bearer test-only-value".to_string());
    assert_eq!(refused(authorization_value), ErrorKind::InvalidInput);

    let mut credential_url = job("credential-url", "running");
    credential_url.progress = serde_json::json!({
        "endpoint": "https://user:test-only-value@example.test/files"
    });
    assert_eq!(refused(credential_url), ErrorKind::InvalidInput);

    let mut credential_detail = job("credential-detail", "failed");
    credential_detail.detail = "Bearer test-only-value".to_string();
    assert_eq!(refused(credential_detail), ErrorKind::InvalidInput);

    let mut oversized = job("oversized", "running");
    oversized.payload = Value::String("x".repeat(JSON_MAX));
    assert_eq!(refused(oversized), ErrorKind::InvalidInput);

    assert!(store.journal().expect("journal should list").is_empty());
}

#[test]
fn pruning_removes_finished_entries_and_keeps_active_ones() {
    let scratch = Scratch::new("operation-journal-remove");
    let store = fresh(&scratch);
    store
        .put_journal_entry(job("active-job", "queued"))
        .expect("active entry should save");
    let mut active_update = job("active-job", "running");
    active_update.created_at = Some(999);
    active_update.updated_at = Some(300);
    active_update.detail = "Running".to_string();
    let updated = store
        .put_journal_entry(active_update)
        .expect("active entry should update");
    assert_eq!(updated.created_at, 100);
    assert_eq!(updated.updated_at, 300);
    assert_eq!(updated.detail, "Running");
    store
        .put_journal_entry(job("finished-job", "completed"))
        .expect("finished entry should save");

    assert_eq!(
        store
            .prune_journal()
            .expect("finished entries should clear"),
        1
    );
    let entries = store.journal().expect("journal should list");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, "active-job");
}

#[test]
fn stale_updates_are_ignored_and_finished_entries_never_change() {
    let scratch = Scratch::new("operation-journal-stale-writes");
    let store = fresh(&scratch);
    let mut running = job("ordered-job", "running");
    running.updated_at = Some(300);
    running.detail = "Latest progress".to_string();
    store
        .put_journal_entry(running)
        .expect("running entry should save");

    let mut stale = job("ordered-job", "paused");
    stale.updated_at = Some(250);
    stale.detail = "Stale pause".to_string();
    let kept = store
        .put_journal_entry(stale)
        .expect("stale writes should be harmless");
    assert_eq!(kept.status, "running");
    assert_eq!(kept.detail, "Latest progress");
    assert_eq!(kept.updated_at, 300);

    let mut completed = job("ordered-job", "completed");
    completed.updated_at = Some(400);
    completed.finished_at = Some(400);
    completed.detail = "Done".to_string();
    let completed = store
        .put_journal_entry(completed)
        .expect("completion should save");
    assert_eq!(completed.status, "completed");
    assert_eq!(completed.finished_at, Some(400));

    let mut late_progress = job("ordered-job", "running");
    late_progress.updated_at = Some(500);
    late_progress.detail = "Late progress".to_string();
    let kept = store
        .put_journal_entry(late_progress)
        .expect("late progress should be ignored");
    assert_eq!(kept.status, "completed");
    assert_eq!(kept.detail, "Done");
    assert_eq!(kept.updated_at, 400);
    assert_eq!(kept.finished_at, Some(400));

    let listed = store.journal().expect("journal should remain readable");
    assert_eq!(listed, vec![kept]);
}
