//! The tables, and bringing a file up to date. `PRAGMA user_version` counts
//! the upgrades a file has had, so each one runs once.

use rusqlite::Connection;

use super::query::{with_tx, Context, Fault, Sql};

/// The upgrades, in order, each a batch of SQL. Add new ones at the end;
/// never change one that has shipped.
pub(super) const UPGRADES: &[&str] = &[V1, V2];

const UPGRADING: &str = "Unable to migrate app store";

/// Timestamps are seconds, except in `recents`, `journal` and
/// `secret_cleanup`, which use milliseconds.
const V1: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS bookmarks (
  id TEXT PRIMARY KEY,
  group_id TEXT NOT NULL DEFAULT 'favorites',
  name TEXT NOT NULL,
  path TEXT NOT NULL UNIQUE,
  icon TEXT NOT NULL DEFAULT 'folder',
  color TEXT,
  position INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS bookmark_groups (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  position INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS bookmarks_by_position ON bookmarks(position);
CREATE INDEX IF NOT EXISTS bookmarks_by_group ON bookmarks(group_id, position);
CREATE INDEX IF NOT EXISTS bookmark_groups_by_position ON bookmark_groups(position);

CREATE TABLE IF NOT EXISTS default_apps (
  type_key TEXT PRIMARY KEY,
  app_id TEXT NOT NULL,
  app_name TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS tags (
  path TEXT PRIMARY KEY,
  color TEXT NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS recents (
  path TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  visited_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS recents_by_visit ON recents(visited_at);

CREATE TABLE IF NOT EXISTS journal (
  id TEXT PRIMARY KEY,
  operation TEXT NOT NULL,
  label TEXT NOT NULL,
  detail TEXT NOT NULL DEFAULT '',
  status TEXT NOT NULL CHECK (
    status IN (
      'queued', 'pending', 'running', 'pausing', 'paused', 'cancelling',
      'completed', 'failed', 'cancelled', 'interrupted'
    )
  ),
  payload TEXT NOT NULL DEFAULT 'null',
  progress TEXT NOT NULL DEFAULT 'null',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  finished_at INTEGER
);

CREATE INDEX IF NOT EXISTS journal_by_status ON journal(status, updated_at DESC);
CREATE INDEX IF NOT EXISTS journal_by_finish ON journal(finished_at DESC, updated_at DESC);

CREATE TABLE IF NOT EXISTS secret_cleanup (
  secret_ref TEXT PRIMARY KEY,
  queued_at INTEGER NOT NULL
);
"#;

/// The journal written by the backend, with what a job needs to resume: the
/// request without its items or passwords, whether it ran as root, a batch
/// rename's step, and each item with how far it got. Statuses lose
/// `pending`, which only the interface used; such jobs were cut short.
/// Entries the interface wrote become jobs that can't resume, or log lines.
const V2: &str = r#"
CREATE TABLE journal_v2 (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK (kind IN ('job', 'log')),
  operation TEXT NOT NULL,
  label TEXT NOT NULL,
  detail TEXT NOT NULL DEFAULT '',
  path TEXT,
  status TEXT NOT NULL CHECK (
    status IN (
      'queued', 'running', 'pausing', 'paused', 'cancelling',
      'completed', 'failed', 'cancelled', 'interrupted'
    )
  ),
  request TEXT,
  as_root INTEGER NOT NULL DEFAULT 0,
  cursor TEXT,
  progress TEXT NOT NULL DEFAULT 'null',
  error TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  finished_at INTEGER,
  dismissed_at INTEGER
);

INSERT INTO journal_v2 (
  id, kind, operation, label, detail, path, status, progress,
  created_at, updated_at, finished_at
)
SELECT
  id,
  CASE WHEN json_extract(payload, '$.kind') = 'log' THEN 'log' ELSE 'job' END,
  operation,
  label,
  detail,
  CASE WHEN json_type(payload, '$.path') = 'text' THEN json_extract(payload, '$.path') END,
  CASE status WHEN 'pending' THEN 'interrupted' ELSE status END,
  progress,
  created_at,
  updated_at,
  CASE status WHEN 'pending' THEN MAX(created_at, updated_at) ELSE finished_at END
FROM journal
WHERE json_valid(payload);

DROP TABLE journal;
ALTER TABLE journal_v2 RENAME TO journal;

CREATE INDEX journal_by_status ON journal(status, updated_at DESC);
CREATE INDEX journal_by_finish ON journal(finished_at DESC, updated_at DESC);

CREATE TABLE journal_items (
  job_id TEXT NOT NULL REFERENCES journal(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  source TEXT NOT NULL,
  target TEXT,
  options TEXT,
  phase TEXT NOT NULL DEFAULT 'pending' CHECK (
    phase IN ('pending', 'placing', 'done', 'failed', 'skipped')
  ),
  stage_ino INTEGER,
  snapshot TEXT,
  error TEXT,
  PRIMARY KEY (job_id, position)
) WITHOUT ROWID;
"#;

/// Whether the file predates Phyle's own schema: it has had upgrades, but
/// none of them made the `meta` table that every Phyle file has.
pub(super) fn predates_schema(conn: &Connection) -> Sql<bool> {
    let applied: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .ctx("Unable to read the app store version")?;
    Ok(applied > 0 && !has_meta(conn)?)
}

fn has_meta(conn: &Connection) -> Sql<bool> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta')",
        [],
        |row| row.get(0),
    )
    .ctx("Unable to read the app store tables")
}

/// Runs every upgrade the file has not had yet, each in its own
/// transaction. A negative version counts as none; a version past the last
/// upgrade means a newer Phyle wrote the file, which is refused untouched.
pub(super) fn upgrade(conn: &Connection) -> Sql<()> {
    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .ctx(UPGRADING)?;

    let applied = conn
        .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
        .ctx("Unable to read the app store version")?;
    let applied = usize::try_from(applied).unwrap_or(0);

    if applied > UPGRADES.len() {
        return Err(Fault::Store(
            "The app store was written by a newer version of Phyle.".to_string(),
        ));
    }

    for (index, sql) in UPGRADES.iter().enumerate().skip(applied) {
        with_tx(conn, UPGRADING, |tx| {
            // Seed only when creating the store. An existing 0.1.x store
            // has no changelog preference, which the UI recognises on upgrade.
            let fresh = index == 0 && !has_meta(tx)?;
            if !already_made(tx, index)? {
                tx.execute_batch(sql).ctx(UPGRADING)?;
            }
            if fresh {
                super::query::put_json(
                    tx,
                    &super::PrefKey::UiChangelog.slot(),
                    &serde_json::json!({ "highest": env!("CARGO_PKG_VERSION"), "since": null }),
                )?;
            }
            tx.pragma_update(None, "user_version", (index + 1) as i64)
                .ctx(UPGRADING)
        })?;
    }

    Ok(())
}

/// Whether upgrade `index` was already made to a file whose version says
/// otherwise. Every upgrade but the journal's rebuild can run twice; that
/// one was made if the journal no longer has the interface's `payload`.
fn already_made(conn: &Connection, index: usize) -> Sql<bool> {
    if index != 1 {
        return Ok(false);
    }
    let has_payload: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info('journal') WHERE name = 'payload')",
            [],
            |row| row.get(0),
        )
        .ctx(UPGRADING)?;
    Ok(!has_payload)
}
