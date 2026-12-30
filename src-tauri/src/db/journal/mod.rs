//! The job journal: one row per job the queue ran, with its items while it
//! runs, and one per line the interface logs. The backend writes the jobs
//! (see [`JournalWriter`]); the Log shows the newest rows; a job a quit or
//! crash cut short comes back from it as interrupted. Its times are in
//! milliseconds.

mod checks;
mod writer;

use rusqlite::types::Type;
use rusqlite::{Connection, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::query::{query_all, with_tx, Context, Fault, Record, Sql};
use super::{now_millis, Db};
use crate::error::Result;

pub use writer::{Batch, ItemPhase, ItemRow, JobFollowUp, JobRow, JournalWriter};

/// How many entries to keep in addition to those the queue still needs.
pub(super) const KEPT_FINISHED: i64 = 200;

// Only history can go. For a failed job, dismissed_at records when the
// queue no longer offers either retry. Quick actions never have a retry.
// A cancellation can still own stages to clean up after a crash.
const CLEARABLE: &str = "finished_at IS NOT NULL AND (
    kind = 'log' OR status = 'completed'
    OR (status IN ('failed', 'interrupted') AND dismissed_at IS NOT NULL)
    OR (status = 'cancelled' AND NOT EXISTS (
        SELECT 1 FROM journal_items WHERE job_id = journal.id
    ))
)";

const READING: &str = "Unable to read the operation journal";
const WRITING: &str = "Unable to update the operation journal";
const RECONCILING: &str = "Unable to reconcile interrupted operation journal entries";

/// What a journal row is: a job the queue ran, or a line the interface
/// logged, such as a rename.
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum JournalKind {
    Job,
    Log,
}

impl JournalKind {
    fn parse(word: &str) -> Option<Self> {
        match word {
            "job" => Some(Self::Job),
            "log" => Some(Self::Log),
            _ => None,
        }
    }
}

/// The newest entries, and whether there is history to clear anywhere in the journal.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JournalPage {
    pub entries: Vec<JournalEntry>,
    pub can_clear: bool,
}

/// A row as the Log shows it.
#[derive(Debug, Clone, Serialize, PartialEq, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JournalEntry {
    pub id: String,
    pub kind: JournalKind,
    pub operation: String,
    pub label: String,
    pub detail: String,
    /// The item a log line is about.
    pub path: Option<String>,
    pub status: String,
    pub progress: Value,
    /// Why a job failed.
    pub error: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub finished_at: Option<i64>,
}

/// A line the interface logs: something done at once, not as a job, such
/// as renaming one item or making a folder.
#[derive(Debug, Clone, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub operation: String,
    pub label: String,
    #[serde(default)]
    pub detail: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub failed: bool,
}

/// A job as the journal kept it, with its items: how a job a restart cut
/// short comes back.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredJob {
    pub id: String,
    pub operation: String,
    pub label: String,
    pub detail: String,
    pub status: String,
    /// The request without its items, as the queue wrote it; `None` for a
    /// job that can't resume.
    pub request: Option<String>,
    pub as_root: bool,
    /// Where a batch rename had got to, as the queue wrote it.
    pub cursor: Option<String>,
    pub progress: Value,
    pub created_at: i64,
    pub updated_at: i64,
    pub items: Vec<StoredItem>,
}

/// One of a job's items as the journal kept it.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredItem {
    pub position: u32,
    pub source: String,
    pub target: Option<String>,
    /// The item's own settings, as the queue wrote them.
    pub options: Option<String>,
    pub phase: ItemPhase,
    /// The inode of the stage about to be put in place, once it was.
    pub stage_ino: Option<u64>,
    /// The source as it was when its stage was put in place.
    pub snapshot: Option<String>,
    pub error: Option<String>,
}

impl Record for JournalEntry {
    const TABLE: &'static str = "journal";
    const COLUMNS: &'static str = "id, kind, operation, label, detail, path, status, progress, \
         error, created_at, updated_at, finished_at";

    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get(0)?,
            kind: kind_column(row, 1)?,
            operation: row.get(2)?,
            label: row.get(3)?,
            detail: row.get(4)?,
            path: row.get(5)?,
            status: row.get(6)?,
            progress: json_column(row, 7)?,
            error: row.get(8)?,
            created_at: row.get(9)?,
            updated_at: row.get(10)?,
            finished_at: row.get(11)?,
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

fn kind_column(row: &Row<'_>, index: usize) -> rusqlite::Result<JournalKind> {
    let word: String = row.get(index)?;
    JournalKind::parse(&word).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            Type::Text,
            format!("unknown journal kind {word}").into(),
        )
    })
}

fn page(conn: &Connection, limit: u32) -> Sql<JournalPage> {
    let entries = JournalEntry::select_all(
        conn,
        "ORDER BY COALESCE(finished_at, updated_at) DESC, created_at DESC, id DESC LIMIT ?1",
        [limit],
    )
    .ctx(READING)?;
    let can_clear = conn
        .query_row(
            &format!("SELECT EXISTS(SELECT 1 FROM journal WHERE {CLEARABLE})"),
            [],
            |row| row.get(0),
        )
        .ctx(READING)?;
    Ok(JournalPage { entries, can_clear })
}

impl Db {
    /// A run can be older than the displayed page and still own output.
    pub(crate) fn tool_history(&self) -> Result<std::collections::HashSet<String>> {
        self.run(|conn| {
            let mut query = conn
                .prepare("SELECT id FROM journal WHERE kind = 'log' AND operation = 'custom-tool'")
                .ctx(READING)?;
            let ids = query
                .query_map([], |row| row.get::<_, String>(0))
                .ctx(READING)?
                .collect::<rusqlite::Result<_>>()
                .ctx(READING)?;
            Ok(ids)
        })
    }

    pub fn journal_list(&self, limit: u32) -> Result<JournalPage> {
        self.run(|conn| with_tx(conn, READING, |tx| page(tx, limit)))
    }

    /// Read back the surviving entries in the same transaction as the delete.
    /// The display limit never restricts which entries are cleared.
    pub fn journal_clear(&self, limit: u32) -> Result<JournalPage> {
        self.run(|conn| {
            with_tx(conn, "Unable to clear the operation journal", |tx| {
                trim(tx, 0).ctx("Unable to clear the operation journal")?;
                page(tx, limit)
            })
        })
    }

    /// Logs `line`, done now, and returns it as stored.
    pub fn journal_log(&self, line: LogLine) -> Result<JournalEntry> {
        self.log_outcome(line, false)
    }

    pub(crate) fn log_outcome(&self, line: LogLine, cancelled: bool) -> Result<JournalEntry> {
        let line = line.checked()?;
        self.run(|conn| {
            with_tx(conn, WRITING, |tx| {
                let id = writer::insert_log(tx, &line, now_millis(), cancelled)?;
                let saved = JournalEntry::select_one(tx, "WHERE id = ?1", [&id])
                    .ctx(READING)?
                    .ok_or_else(|| Fault::Store(READING.to_string()))?;
                prune(tx)?;
                Ok(saved)
            })
        })
    }

    /// The jobs a quit or crash cut short that aren't dismissed yet, oldest
    /// first, with their items.
    pub fn interrupted_jobs(&self) -> Result<Vec<StoredJob>> {
        self.run(|conn| {
            stored_jobs(
                conn,
                "WHERE kind = 'job' AND status = 'interrupted' AND dismissed_at IS NULL",
            )
        })
    }

    /// The jobs a crash cut short while they were cancelling: their stages
    /// may still be on disk, and their items say where.
    pub fn stranded_jobs(&self) -> Result<Vec<StoredJob>> {
        self.run(|conn| {
            stored_jobs(
                conn,
                "WHERE kind = 'job' AND status = 'cancelled' \
                 AND EXISTS (SELECT 1 FROM journal_items WHERE job_id = journal.id)",
            )
        })
    }
}

/// The jobs matching `filter`, oldest first, with their items.
fn stored_jobs(conn: &Connection, filter: &str) -> Sql<Vec<StoredJob>> {
    let sql = format!(
        "SELECT id, operation, label, detail, status, request, as_root, cursor, progress, \
         created_at, updated_at FROM journal {filter} ORDER BY created_at ASC, id ASC"
    );
    let mut jobs: Vec<StoredJob> = query_all(conn, &sql, [], |row| {
        Ok(StoredJob {
            id: row.get(0)?,
            operation: row.get(1)?,
            label: row.get(2)?,
            detail: row.get(3)?,
            status: row.get(4)?,
            request: row.get(5)?,
            as_root: row.get(6)?,
            cursor: row.get(7)?,
            progress: json_column(row, 8)?,
            created_at: row.get(9)?,
            updated_at: row.get(10)?,
            items: Vec::new(),
        })
    })
    .ctx(READING)?;

    for job in &mut jobs {
        job.items = query_all(
            conn,
            "SELECT position, source, target, options, phase, stage_ino, snapshot, error \
             FROM journal_items WHERE job_id = ?1 ORDER BY position",
            [&job.id],
            |row| {
                let phase: String = row.get(4)?;
                Ok(StoredItem {
                    position: row.get(0)?,
                    source: row.get(1)?,
                    target: row.get(2)?,
                    options: row.get(3)?,
                    phase: ItemPhase::parse(&phase).unwrap_or(ItemPhase::Pending),
                    stage_ino: row.get::<_, Option<i64>>(5)?.map(|ino| ino as u64),
                    snapshot: row.get(6)?,
                    error: row.get(7)?,
                })
            },
        )
        .ctx(READING)?;
    }
    Ok(jobs)
}

/// Settles the jobs the last Phyle left unfinished, as it opens: those
/// queued, running or paused were cut short and are interrupted, and those
/// cancelling are cancelled, their items kept so their stages can be found.
/// Then prunes.
pub(super) fn reconcile(conn: &Connection) -> Sql<()> {
    with_tx(conn, RECONCILING, |tx| {
        tx.execute(
            "UPDATE journal
             SET status = 'interrupted',
                 finished_at = MAX(created_at, updated_at)
             WHERE kind = 'job' AND status IN ('queued', 'running', 'pausing', 'paused')",
            [],
        )
        .ctx(RECONCILING)?;
        tx.execute(
            "UPDATE journal
             SET status = 'cancelled',
                 finished_at = MAX(created_at, updated_at)
             WHERE kind = 'job' AND status = 'cancelling'",
            [],
        )
        .ctx(RECONCILING)?;
        // Failed jobs, unlike interruptions, cannot be retried after a restart.
        tx.execute(
            "UPDATE journal SET dismissed_at = ?1
             WHERE kind = 'job' AND status = 'failed' AND dismissed_at IS NULL",
            [now_millis()],
        )
        .ctx(RECONCILING)?;
        prune(tx)
    })
}

fn prune(conn: &Connection) -> Sql<()> {
    trim(conn, KEPT_FINISHED).ctx("Unable to prune the operation journal")
}

fn trim(conn: &Connection, keep: i64) -> rusqlite::Result<()> {
    conn.execute(
        &format!(
            "DELETE FROM journal WHERE id IN (
               SELECT id FROM journal WHERE {CLEARABLE}
               ORDER BY finished_at DESC, updated_at DESC, id DESC
               LIMIT -1 OFFSET ?1
             )"
        ),
        [keep],
    )?;
    Ok(())
}
