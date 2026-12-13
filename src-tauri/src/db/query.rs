//! What every table builds on: wording a failure, reading rows into a type,
//! transactions, and JSON values kept in the `meta` table.

use std::fmt::Display;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Params, Row};
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::{Error, ErrorKind};

/// A failed database step, before it is placed at the store file.
#[derive(Debug)]
pub(super) enum Fault {
    /// The store itself failed. The message is complete; the error belongs
    /// to the store file.
    Store(String),
    /// Any other error, already complete.
    Other(Error),
}

/// The result of a database step.
pub(super) type Sql<T> = Result<T, Fault>;

impl Fault {
    /// The error to report, with a store failure placed at `store`.
    pub(super) fn at(self, store: &Path) -> Error {
        match self {
            Self::Store(message) => Error::new(ErrorKind::Db, message).at(store.to_string_lossy()),
            Self::Other(error) => error,
        }
    }
}

impl From<Error> for Fault {
    fn from(error: Error) -> Self {
        Self::Other(error)
    }
}

/// Turns any failure into a store failure worded "{action}: {error}".
pub(super) trait Context<T> {
    fn ctx(self, action: impl Display) -> Sql<T>;
}

impl<T, E: Display> Context<T> for Result<T, E> {
    fn ctx(self, action: impl Display) -> Sql<T> {
        self.map_err(|error| Fault::Store(format!("{action}: {error}")))
    }
}

/// Runs `sql` and maps every row it returns.
pub(super) fn query_all<T, C: FromIterator<T>>(
    conn: &Connection,
    sql: &str,
    params: impl Params,
    mapper: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<C> {
    let mut statement = conn.prepare(sql)?;
    let rows = statement.query_map(params, mapper)?;
    rows.collect()
}

/// How a transaction's own failures are worded: when it starts, and when it
/// commits. A single string words both.
pub(super) struct TxWords {
    begin: &'static str,
    commit: &'static str,
}

impl From<&'static str> for TxWords {
    fn from(action: &'static str) -> Self {
        Self {
            begin: action,
            commit: action,
        }
    }
}

impl From<(&'static str, &'static str)> for TxWords {
    fn from((begin, commit): (&'static str, &'static str)) -> Self {
        Self { begin, commit }
    }
}

/// Runs `body` in a transaction and commits it. An error from `body` rolls
/// the transaction back.
pub(super) fn with_tx<T>(
    conn: &Connection,
    words: impl Into<TxWords>,
    body: impl FnOnce(&Connection) -> Sql<T>,
) -> Sql<T> {
    let words = words.into();
    let tx = conn.unchecked_transaction().ctx(words.begin)?;
    let value = body(&tx)?;
    tx.commit().ctx(words.commit)?;
    Ok(value)
}

/// A row type: its table, its columns in the order `from_row` reads them,
/// and how to read one.
pub(super) trait Record: Sized {
    const TABLE: &'static str;
    const COLUMNS: &'static str;

    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self>;

    /// A `SELECT` of every column, followed by `rest`: a `WHERE` or an
    /// `ORDER BY`.
    fn select(rest: &str) -> String {
        format!("SELECT {} FROM {} {rest}", Self::COLUMNS, Self::TABLE)
    }

    /// Every matching row.
    fn select_all<C: FromIterator<Self>>(
        conn: &Connection,
        rest: &str,
        params: impl Params,
    ) -> rusqlite::Result<C> {
        query_all(conn, &Self::select(rest), params, Self::from_row)
    }

    /// The first matching row, if there is one.
    fn select_one(
        conn: &Connection,
        rest: &str,
        params: impl Params,
    ) -> rusqlite::Result<Option<Self>> {
        conn.query_row(&Self::select(rest), params, Self::from_row)
            .optional()
    }

    /// `{verb} INTO` the table, with a numbered placeholder for every
    /// column. `verb` says how: `INSERT`, `INSERT OR IGNORE` or
    /// `INSERT OR REPLACE`.
    fn insert_sql(verb: &str) -> String {
        let slots = (1..=Self::COLUMNS.split(',').count())
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "{verb} INTO {} ({}) VALUES ({slots})",
            Self::TABLE,
            Self::COLUMNS
        )
    }

    /// Writes `values`, one per column, as a new row.
    fn insert_row(conn: &Connection, verb: &str, values: impl Params) -> rusqlite::Result<usize> {
        conn.execute(&Self::insert_sql(verb), values)
    }
}

/// A JSON value kept under one key of the `meta` table, and the noun its
/// error messages use.
pub(super) struct Slot {
    pub key: &'static str,
    pub noun: &'static str,
}

/// The raw text under `key` in the `meta` table.
pub(super) fn meta_get(conn: &Connection, key: &str) -> rusqlite::Result<Option<String>> {
    conn.query_row("SELECT value FROM meta WHERE key = ?1", [key], |row| {
        row.get(0)
    })
    .optional()
}

/// Sets the raw text under `key` in the `meta` table.
pub(super) fn meta_put(conn: &Connection, key: &str, value: &str) -> rusqlite::Result<usize> {
    conn.execute(
        "INSERT OR REPLACE INTO meta (key, value) VALUES (?1, ?2)",
        [key, value],
    )
}

/// The slot's value, parsed; `None` if it was never saved.
pub(super) fn get_json<T: DeserializeOwned>(conn: &Connection, slot: &Slot) -> Sql<Option<T>> {
    let Some(text) = meta_get(conn, slot.key).ctx(format_args!("Unable to read {}", slot.noun))?
    else {
        return Ok(None);
    };

    serde_json::from_str(&text)
        .map(Some)
        .ctx(format_args!("Unable to parse saved {}", slot.noun))
}

/// Saves `value` in the slot, replacing what was there.
pub(super) fn put_json<T: Serialize + ?Sized>(
    conn: &Connection,
    slot: &Slot,
    value: &T,
) -> Sql<()> {
    let text =
        serde_json::to_string(value).ctx(format_args!("Unable to serialize {}", slot.noun))?;
    meta_put(conn, slot.key, &text).ctx(format_args!("Unable to save {}", slot.noun))?;
    Ok(())
}
