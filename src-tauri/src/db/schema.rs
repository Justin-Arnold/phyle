//! The tables, and bringing a file up to date. `PRAGMA user_version` counts
//! the upgrades a file has had, so each one runs once.

use rusqlite::Connection;

use super::query::{with_tx, Context, Fault, Sql};

/// The upgrades, in order, each a batch of SQL. Add new ones at the end;
/// never change one that has shipped.
pub(super) const UPGRADES: &[&str] = &[
    include_str!("migrations/001_initial.up.sql"),
    include_str!("migrations/002_journal.up.sql"),
];

const UPGRADING: &str = "Unable to migrate app store";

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
