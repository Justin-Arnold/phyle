//! Database maintenance runs under the profile lock, before any writes,
//! journal replay, keyring cleanup or remote connections.
mod backups;
mod files;
#[cfg(test)]
mod tests;
mod ui;

use super::{
    migrate,
    query::{Context, Fault, Sql},
};
pub use backups::BackupSettings;
use backups::Choice;
#[cfg(test)]
use rusqlite::Connection;
use std::path::{Path, PathBuf};
pub use ui::{command, select_folder};

pub(super) struct Prompts {
    fallback: fn(&str) -> Choice,
}

#[cfg(test)]
pub(super) const SILENT: Prompts = Prompts {
    fallback: |_| Choice::Cancel,
};
pub(super) use ui::DESKTOP;

fn fail<T>(message: impl Into<String>) -> Sql<T> {
    Err(Fault::Store(message.into()))
}

pub(super) fn before_open(path: &Path, ask: &Prompts) -> Sql<Option<PathBuf>> {
    if path.is_file() {
        let source = files::read_only(path)?;
        let version = migrate::version(&source)?;
        if version > migrate::CURRENT {
            return fail("The app store was written by a newer version of Phyle.");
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
                return Ok(Some(backup));
            }
        }
    }
    Ok(None)
}

pub(super) fn reopen(path: &Path) -> Sql<()> {
    files::verify(&files::read_only(path)?, migrate::CURRENT)
}

pub(super) fn after_open(path: &Path, backup: Option<&Path>) {
    if let Some(saved) = backup {
        backups::prune(path, saved);
    }
}
