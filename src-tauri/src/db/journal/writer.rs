//! Writing the journal as jobs run, on a connection of its own so a write
//! never waits behind a command, nor a command behind a write. Each
//! [`JournalWriter::write`] is one transaction, so the queue can group what
//! it has to say into one commit.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;

use super::checks::{fitted, Status};
use super::{prune, LogLine, WRITING};
use crate::db::query::{Context, Sql};
use crate::db::{configure, tags, Db};
use crate::error::{Error, ErrorKind, Result};

/// What the queue still needs after a failure or cancellation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobFollowUp {
    None,
    Retry,
    Cleanup,
}

/// A job as it's first written, before it can start.
#[derive(Debug, Clone, PartialEq)]
pub struct JobRow {
    pub id: String,
    pub operation: String,
    pub label: String,
    pub detail: String,
    /// The request without its items or passwords; `None` when it can't
    /// resume.
    pub request: Option<String>,
    pub as_root: bool,
    pub created_at: i64,
    pub items: Vec<ItemRow>,
}

/// One of a job's items, as it's first written.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemRow {
    pub position: u32,
    pub source: String,
    pub target: Option<String>,
    pub options: Option<String>,
}

/// How far an item got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemPhase {
    Pending,
    /// Its stage is about to be put in place; the stage's inode and a
    /// snapshot of the source are written first.
    Placing,
    Done,
    Failed,
    Skipped,
}

impl ItemPhase {
    fn word(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Placing => "placing",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }

    pub(super) fn parse(word: &str) -> Option<Self> {
        [
            Self::Pending,
            Self::Placing,
            Self::Done,
            Self::Failed,
            Self::Skipped,
        ]
        .into_iter()
        .find(|phase| phase.word() == word)
    }
}

/// The journal's own connection to the store.
pub struct JournalWriter {
    conn: Connection,
    path: PathBuf,
    tags: Arc<Mutex<HashMap<String, String>>>,
    /// How many commits have moved tags, so the journal can tell the UI.
    tag_moves: u64,
}

impl Db {
    /// A writer for the journal, on a connection of its own.
    pub fn journal_writer(&self) -> Result<JournalWriter> {
        let conn = Connection::open(&self.path)
            .ctx("Unable to open app store")
            .and_then(|conn| {
                configure(&conn)?;
                conn.pragma_update(None, "wal_autocheckpoint", 0)
                    .ctx("Unable to configure the app store")?;
                Ok(conn)
            })
            .map_err(|fault| fault.at(&self.path))?;
        Ok(JournalWriter {
            conn,
            path: self.path.clone(),
            tags: self.tags.clone(),
            tag_moves: 0,
        })
    }
}

impl JournalWriter {
    /// Runs `body` as one transaction and commits it. An error from `body`
    /// rolls it all back.
    pub fn write<T>(&mut self, body: impl FnOnce(&Batch<'_>) -> Result<T>) -> Result<T> {
        let tx = self
            .conn
            .transaction()
            .ctx(WRITING)
            .map_err(|fault| fault.at(&self.path))?;
        let batch = Batch {
            conn: &tx,
            path: &self.path,
            moved_tags: RefCell::new(Vec::new()),
        };
        let value = body(&batch)?;
        let moved_tags = batch.moved_tags.into_inner();
        tx.commit()
            .ctx(WRITING)
            .map_err(|fault| fault.at(&self.path))?;

        if moved_tags.iter().any(|moved| !moved.is_empty()) {
            let mut cache = self.tags.lock().unwrap_or_else(|held| held.into_inner());
            for moved in &moved_tags {
                tags::move_cached(&mut cache, moved);
            }
            self.tag_moves += 1;
        }
        Ok(value)
    }

    /// How many commits have moved tags so far.
    pub fn tag_moves(&self) -> u64 {
        self.tag_moves
    }

    /// Writes what it can of the log into the file without waiting on
    /// anyone reading it, so the log doesn't grow without end.
    pub fn checkpoint(&self) -> Result<()> {
        self.conn
            .query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))
            .ctx("Unable to write the app store's log into it")
            .map_err(|fault| fault.at(&self.path))
    }
}

/// What one transaction writes.
pub struct Batch<'a> {
    conn: &'a Connection,
    path: &'a Path,
    /// Tags moved, for the in-memory colors once the commit is done.
    moved_tags: RefCell<Vec<Vec<tags::Moved>>>,
}

impl Batch<'_> {
    fn done<T>(&self, result: Sql<T>) -> Result<T> {
        result.map_err(|fault| fault.at(self.path))
    }

    /// Writes a new job, queued, with its items pending.
    pub fn insert_job(&self, job: &JobRow) -> Result<()> {
        self.done((|| {
            let label = fitted(&job.label, &job.operation, super::checks::LABEL_MAX);
            let detail = fitted(&job.detail, "", super::checks::DETAIL_MAX);
            self.conn
                .execute(
                    "INSERT INTO journal (
                       id, kind, operation, label, detail, status, request, as_root,
                       created_at, updated_at
                     ) VALUES (?1, 'job', ?2, ?3, ?4, 'queued', ?5, ?6, ?7, ?7)",
                    params![
                        job.id,
                        job.operation,
                        label,
                        detail,
                        job.request,
                        job.as_root,
                        job.created_at
                    ],
                )
                .ctx(WRITING)?;
            insert_items(self.conn, &job.id, &job.items)
        })())
    }

    /// A retry needs the job ID. Resuming and cleaning up also need the items.
    /// Requeueing resets both the finish time and the dismissal marker.
    pub fn set_status(
        &self,
        id: &str,
        status: &str,
        error: Option<&str>,
        follow_up: JobFollowUp,
        at: i64,
    ) -> Result<()> {
        let parsed = Status::parse(status).ok_or_else(|| {
            Error::new(
                ErrorKind::InvalidInput,
                "Operation journal status is not supported.",
            )
        })?;
        let finished = parsed.is_final();
        self.done((|| {
            self.conn
                .execute(
                    "UPDATE journal
                     SET status = ?2,
                         error = ?3,
                         updated_at = MAX(updated_at, ?4),
                         finished_at = CASE WHEN ?5 THEN MAX(updated_at, ?4) END,
                         dismissed_at = CASE WHEN ?2 = 'failed' AND NOT ?6 THEN ?4 END
                     WHERE id = ?1",
                    params![
                        id,
                        status,
                        error,
                        at,
                        finished,
                        follow_up == JobFollowUp::Retry
                    ],
                )
                .ctx(WRITING)?;
            if finished && parsed != Status::Interrupted && follow_up != JobFollowUp::Cleanup {
                forget_items(self.conn, id)?;
                if follow_up == JobFollowUp::None {
                    prune(self.conn)?;
                }
            }
            Ok(())
        })())
    }

    /// Sets how far a job has got.
    pub fn set_progress(&self, id: &str, progress: &Value, at: i64) -> Result<()> {
        self.done((|| {
            let text = serde_json::to_string(progress).ctx(WRITING)?;
            self.conn
                .execute(
                    "UPDATE journal SET progress = ?2, updated_at = MAX(updated_at, ?3)
                     WHERE id = ?1",
                    params![id, text, at],
                )
                .ctx(WRITING)?;
            Ok(())
        })())
    }

    /// Sets how far each of `changes`' items got, with its error if it
    /// failed.
    pub fn item_phases(
        &self,
        id: &str,
        changes: &[(u32, ItemPhase, Option<String>)],
    ) -> Result<()> {
        self.done((|| {
            let mut statement = self
                .conn
                .prepare_cached(
                    "UPDATE journal_items SET phase = ?3, error = ?4
                     WHERE job_id = ?1 AND position = ?2",
                )
                .ctx(WRITING)?;
            for (position, phase, error) in changes {
                statement
                    .execute(params![id, position, phase.word(), error])
                    .ctx(WRITING)?;
            }
            Ok(())
        })())
    }

    /// Says an item's stage is about to be put in place: the stage's inode,
    /// and the source as it is now.
    pub fn placing(&self, id: &str, position: u32, stage_ino: u64, snapshot: &str) -> Result<()> {
        self.done((|| {
            self.conn
                .execute(
                    "UPDATE journal_items
                     SET phase = 'placing', stage_ino = ?3, snapshot = ?4
                     WHERE job_id = ?1 AND position = ?2",
                    params![id, position, stage_ino as i64, snapshot],
                )
                .ctx(WRITING)?;
            Ok(())
        })())
    }

    /// Sets where a batch rename has got to.
    pub fn cursor(&self, id: &str, cursor: &str) -> Result<()> {
        self.done((|| {
            self.conn
                .execute(
                    "UPDATE journal SET cursor = ?2 WHERE id = ?1",
                    params![id, cursor],
                )
                .ctx(WRITING)?;
            Ok(())
        })())
    }

    /// Writes items again, pending: those a retry runs.
    pub fn add_items(&self, id: &str, items: &[ItemRow]) -> Result<()> {
        self.done(insert_items(self.conn, id, items))
    }

    /// A dismissal releases an interruption or a retry. A cancellation's
    /// items belong to the cleanup task even after the job leaves Work.
    pub fn dismiss(&self, id: &str, at: i64) -> Result<()> {
        self.done((|| {
            let changed = self.conn
                .execute(
                    "UPDATE journal SET dismissed_at = ?2
                     WHERE id = ?1 AND status IN ('interrupted', 'failed') AND dismissed_at IS NULL",
                    params![id, at],
                )
                .ctx(WRITING)?;
            if changed > 0 {
                forget_items(self.conn, id)?;
                prune(self.conn)?;
            }
            Ok(())
        })())
    }

    /// Drops what a job needs to resume, so it never can.
    pub fn unresumable(&self, id: &str) -> Result<()> {
        self.done((|| {
            self.conn
                .execute("UPDATE journal SET request = NULL WHERE id = ?1", [id])
                .ctx(WRITING)?;
            Ok(())
        })())
    }

    /// Forgets a job's items, once nothing needs them.
    pub fn forget_items(&self, id: &str) -> Result<()> {
        self.done(forget_items(self.conn, id).and_then(|()| prune(self.conn)))
    }

    /// Moves the tag of each item that moved, from its old path to its new
    /// one, all at once: see [`tags::move_rows`].
    pub fn move_tags(&self, moves: &[(String, String)]) -> Result<()> {
        let moved = self.done(tags::move_rows(self.conn, moves))?;
        self.moved_tags.borrow_mut().push(moved);
        Ok(())
    }

    /// Logs `line` as done now.
    pub fn log_line(&self, line: LogLine, at: i64) -> Result<String> {
        let line = line.checked()?;
        self.done((|| {
            let id = insert_log(self.conn, &line, at, false)?;
            prune(self.conn)?;
            Ok(id)
        })())
    }

    /// The job's status, if it's in the journal.
    pub fn status(&self, id: &str) -> Result<Option<String>> {
        self.done(
            self.conn
                .query_row("SELECT status FROM journal WHERE id = ?1", [id], |row| {
                    row.get(0)
                })
                .optional()
                .ctx(WRITING),
        )
    }
}

fn insert_items(conn: &Connection, id: &str, items: &[ItemRow]) -> Sql<()> {
    let mut statement = conn
        .prepare_cached(
            "INSERT OR REPLACE INTO journal_items (job_id, position, source, target, options)
             VALUES (?1, ?2, ?3, ?4, ?5)",
        )
        .ctx(WRITING)?;
    for item in items {
        statement
            .execute(params![
                id,
                item.position,
                item.source,
                item.target,
                item.options
            ])
            .ctx(WRITING)?;
    }
    Ok(())
}

fn forget_items(conn: &Connection, id: &str) -> Sql<()> {
    conn.execute("DELETE FROM journal_items WHERE job_id = ?1", [id])
        .ctx(WRITING)?;
    Ok(())
}

/// Log lines made in the same millisecond still get their own ids.
static LOGGED: AtomicU64 = AtomicU64::new(0);

/// Writes a checked line, done at `at`, and returns its id.
pub(super) fn insert_log(
    conn: &Connection,
    line: &LogLine,
    at: i64,
    cancelled: bool,
) -> Sql<String> {
    let id = format!("log-{at:x}-{}", LOGGED.fetch_add(1, Ordering::Relaxed) + 1);
    let status = if cancelled {
        "cancelled"
    } else if line.failed {
        "failed"
    } else {
        "completed"
    };
    conn.execute(
        "INSERT INTO journal (
           id, kind, operation, label, detail, path, status, created_at, updated_at,
           finished_at
         ) VALUES (?1, 'log', ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?7)",
        params![
            id,
            line.operation,
            line.label,
            line.detail,
            line.path,
            status,
            at
        ],
    )
    .ctx(WRITING)?;
    Ok(id)
}
