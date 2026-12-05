//! The tables, and bringing a file up to date. `PRAGMA user_version` counts
//! the upgrades a file has had, so each one runs once.

use rusqlite::Connection;

use super::query::{with_tx, Context, Fault, Sql};

/// The upgrades, in order, each a batch of SQL. Add new ones at the end;
/// never change one that has shipped.
pub(super) const UPGRADES: &[&str] = &[V1];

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

/// Whether the file predates Phyle's own schema: it has had upgrades, but
/// none of them made the `meta` table that every Phyle file has.
pub(super) fn predates_schema(conn: &Connection) -> Sql<bool> {
    let applied: i64 = conn
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .ctx("Unable to read the app store version")?;
    let has_meta: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'meta')",
            [],
            |row| row.get(0),
        )
        .ctx("Unable to read the app store tables")?;

    Ok(applied > 0 && !has_meta)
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
            tx.execute_batch(sql).ctx(UPGRADING)?;
            tx.pragma_update(None, "user_version", (index + 1) as i64)
                .ctx(UPGRADING)
        })?;
    }

    Ok(())
}
