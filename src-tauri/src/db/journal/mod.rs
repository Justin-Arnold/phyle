//! The job journal: one row per background job, so the UI can show what ran
//! and what a restart cut short. Its times are in milliseconds.

mod checks;

use rusqlite::types::Type;
use rusqlite::{params, Connection, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::query::{with_tx, Context, Record, Sql};
use super::{now_millis, Db};
use crate::error::Result;
use checks::Checked;

#[cfg(test)]
pub(super) use checks::{Status, JSON_MAX};

/// How many finished entries are kept; older ones are pruned.
pub(super) const KEPT_FINISHED: i64 = 200;

const READING: &str = "Unable to read the operation journal";
const WRITING: &str = "Unable to update the operation journal";
const RECONCILING: &str = "Unable to reconcile interrupted operation journal entries";

/// A job as the journal holds it.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub id: String,
    pub operation: String,
    pub label: String,
    pub detail: String,
    pub status: String,
    pub payload: Value,
    pub progress: Value,
    pub created_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
}

/// A job's latest state, as the UI sends it. Missing times are filled in.
#[derive(Debug, Clone, Deserialize, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JournalUpdate {
    pub id: String,
    pub operation: String,
    pub label: String,
    #[serde(default)]
    pub detail: String,
    pub status: String,
    #[serde(default)]
    pub payload: Value,
    #[serde(default)]
    pub progress: Value,
    #[serde(default)]
    pub created_at: Option<i64>,
    #[serde(default)]
    pub updated_at: Option<i64>,
    #[serde(default)]
    pub finished_at: Option<i64>,
}

impl Record for JournalEntry {
    const TABLE: &'static str = "journal";
    const COLUMNS: &'static str = "id, operation, label, detail, status, payload, progress, \
         created_at, updated_at, finished_at";

    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        let payload = json_column(row, 5)?;
        let progress = json_column(row, 6)?;

        Ok(Self {
            id: row.get(0)?,
            operation: row.get(1)?,
            label: row.get(2)?,
            detail: row.get(3)?,
            status: row.get(4)?,
            payload,
            progress,
            created_at: row.get(7)?,
            updated_at: row.get(8)?,
            finished_at: row.get(9)?,
        })
    }
}

/// Parses the JSON text in column `index`.
fn json_column(row: &Row<'_>, index: usize) -> rusqlite::Result<Value> {
    let text: String = row.get(index)?;
    serde_json::from_str(&text).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(index, Type::Text, Box::new(error))
    })
}

/// Writes an entry unless the stored one is finished or newer. The
/// condition sits in the statement, so another connection cannot slip in
/// between the read and the write.
fn upsert_sql() -> String {
    format!(
        "{} ON CONFLICT(id) DO UPDATE SET
           operation = excluded.operation,
           label = excluded.label,
           detail = excluded.detail,
           status = excluded.status,
           payload = excluded.payload,
           progress = excluded.progress,
           updated_at = excluded.updated_at,
           finished_at = excluded.finished_at
         WHERE journal.finished_at IS NULL
           AND excluded.updated_at >= journal.updated_at",
        JournalEntry::insert_sql("INSERT")
    )
}

impl Db {
    /// Every entry, oldest first.
    pub fn journal(&self) -> Result<Vec<JournalEntry>> {
        self.run(|conn| {
            JournalEntry::select_all(conn, "ORDER BY created_at ASC, id ASC", []).ctx(READING)
        })
    }

    /// Saves a job's latest state and returns the entry as stored.
    ///
    /// A finished entry never changes again, and an update older than the
    /// stored one is ignored; either way the stored entry comes back.
    pub fn put_journal_entry(&self, update: JournalUpdate) -> Result<JournalEntry> {
        let Checked {
            update,
            status,
            payload_text,
            progress_text,
        } = update.checked()?;

        self.run(|conn| {
            let stored =
                JournalEntry::select_one(conn, "WHERE id = ?1", [&update.id]).ctx(READING)?;
            let entry = update.stamped(status, stored.as_ref(), now_millis())?;

            if let Some(stored) = stored.filter(|stored| {
                stored.finished_at.is_some() || entry.updated_at < stored.updated_at
            }) {
                return Ok(stored);
            }

            with_tx(conn, WRITING, |tx| {
                tx.execute(
                    &upsert_sql(),
                    params![
                        entry.id,
                        entry.operation,
                        entry.label,
                        entry.detail,
                        entry.status,
                        payload_text,
                        progress_text,
                        entry.created_at,
                        entry.updated_at,
                        entry.finished_at,
                    ],
                )
                .ctx(WRITING)?;
                let saved = tx
                    .query_row(
                        &JournalEntry::select("WHERE id = ?1"),
                        [&entry.id],
                        JournalEntry::from_row,
                    )
                    .ctx("Unable to read the updated operation journal")?;
                prune(tx)?;
                Ok(saved)
            })
        })
    }

    /// Removes every finished entry and returns how many there were.
    pub fn prune_journal(&self) -> Result<u64> {
        self.run(|conn| {
            let removed = conn
                .execute("DELETE FROM journal WHERE finished_at IS NOT NULL", [])
                .ctx("Unable to clear finished operation journal entries")?;
            Ok(removed as u64)
        })
    }
}

/// Marks the jobs a restart cut short as interrupted, finished now (or at
/// their last update, if that is later), then prunes.
pub(super) fn reconcile(conn: &Connection) -> Sql<()> {
    let now = now_millis();

    with_tx(conn, RECONCILING, |tx| {
        tx.execute(
            "UPDATE journal
             SET status = 'interrupted',
                 updated_at = MAX(created_at, updated_at, ?1),
                 finished_at = MAX(created_at, updated_at, ?1)
             WHERE status IN ('running', 'pausing', 'paused', 'cancelling')",
            [now],
        )
        .ctx(RECONCILING)?;
        prune(tx)
    })
}

/// Keeps only the newest finished entries. Unfinished ones are never pruned.
fn prune(conn: &Connection) -> Sql<()> {
    conn.execute(
        "DELETE FROM journal WHERE id IN (
           SELECT id FROM journal
           WHERE finished_at IS NOT NULL
           ORDER BY finished_at DESC, updated_at DESC, id DESC
           LIMIT -1 OFFSET ?1
         )",
        [KEPT_FINISHED],
    )
    .ctx("Unable to prune the operation journal")?;
    Ok(())
}
