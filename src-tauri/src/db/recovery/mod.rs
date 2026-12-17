//! Database maintenance runs under the profile lock, before any writes,
//! journal replay, keyring cleanup or remote connections.
mod backups;
mod files;
mod restore;
mod rollback;
#[cfg(test)]
mod tests;
mod ui;

use super::{
    migrate,
    query::{self, Context, Fault, Sql},
};
pub use backups::BackupSettings;
use backups::Choice;
use rusqlite::Connection;
use std::path::{Path, PathBuf};
pub use ui::{command, opening_failed, select_folder};

pub(super) struct Prompts {
    fallback: fn(&str) -> Choice,
    downgrade: fn(&str) -> bool,
}

#[cfg(test)]
pub(super) const SILENT: Prompts = Prompts {
    fallback: |_| Choice::Cancel,
    downgrade: |_| false,
};
pub(super) use ui::DESKTOP;

fn fail<T>(message: impl Into<String>) -> Sql<T> {
    Err(Fault::Store(message.into()))
}

pub(super) fn before_open(path: &Path, ask: &Prompts) -> Sql<Option<PathBuf>> {
    if restore::interrupted(path) {
        return fail(
            "A previous restore was interrupted. Open recovery to restore a verified backup.",
        );
    }
    if path.is_file() {
        let source = files::read_only(path)?;
        let version = migrate::version(&source)?;
        if version > migrate::CURRENT {
            return rollback::activate(path, source, version, ask).map(Some);
        }
        // Keep the pre-Phyle store as phyle.db.old. Never replace an
        // unknown database just because it lacks the metadata table.
        if migrate::predates_schema(&source)? {
            drop(source);
            super::location::keep_aside(path)?;
        } else if !migrate::fresh(&source)? {
            if !migrate::has_table(&source, "meta")? {
                return fail("Unknown database format. The file has been left in place.");
            }
            if version < migrate::CURRENT {
                let backup = backups::before(path, &source, ask.fallback)?;
                rollback::invalidate(path)?;
                return Ok(Some(backup));
            }
        }
    }
    rollback::invalidate(path)?;
    Ok(None)
}

/// Only consume database structures produced by the migrations we ship.
/// A version number alone can't rule out a foreign database or extra triggers.
fn check_schema(conn: &Connection, v: usize) -> Sql<()> {
    if v > migrate::CURRENT {
        return fail(format!("V{v} needs a newer version of Phyle."));
    }
    let objects = |c: &Connection| {
        query::query_all::<(String, String, String), Vec<_>>(
            c,
            "SELECT type,name,sql FROM sqlite_schema
             WHERE name NOT GLOB 'sqlite_*' AND sql IS NOT NULL ORDER BY type,name",
            [],
            |r| {
                let name: String = r.get(1)?;
                let mut sql: String = r.get(2)?;
                // The early unversioned metadata table had different whitespace.
                if name == "meta" {
                    sql.retain(|c| !c.is_ascii_whitespace());
                }
                Ok((r.get(0)?, name, sql))
            },
        )
        .ctx("Cannot read database structure")
    };
    let actual = objects(conn)?;
    let expected = Connection::open_in_memory().ctx("Cannot check backup structure")?;
    for sql in migrate::UPGRADES
        .iter()
        .copied()
        .chain(migrate::PAIRS.iter().map(|p| p.up))
        .take(if v == 0 { migrate::BASE } else { v })
    {
        expected
            .execute_batch(sql)
            .ctx("Cannot reproduce the expected schema")?;
        // V0 can hold just metadata, or a legacy schema with its version reset.
        if v == 0 {
            let known = objects(&expected)?;
            if actual.iter().all(|entry| known.contains(entry)) {
                return Ok(());
            }
        }
    }
    if actual != objects(&expected)? {
        return fail("Unexpected tables, indexes or triggers in this backup.");
    }
    Ok(())
}

pub(super) fn reopen(path: &Path) -> Sql<()> {
    files::verify(&files::read_only(path)?, migrate::CURRENT)
}

pub(super) fn after_open(path: &Path, backup: Option<&Path>) {
    if let Some(saved) = backup {
        backups::prune(path, saved);
    }
}
