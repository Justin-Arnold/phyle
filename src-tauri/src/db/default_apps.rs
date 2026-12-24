//! The app each file type opens with by default, keyed by the file type's
//! key (such as `mime:text/plain`).

use std::collections::BTreeMap;

use rusqlite::{params, Row};
use serde::Serialize;

use super::query::{with_tx, Context, Record};
use super::{now_secs, Db};
use crate::error::{Error, ErrorKind, Result};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DefaultApp {
    pub file_type_key: String,
    pub app_id: String,
    pub app_name: String,
    pub updated_at: i64,
}

impl Record for DefaultApp {
    const TABLE: &'static str = "default_apps";
    const COLUMNS: &'static str = "type_key, app_id, app_name, updated_at";

    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            file_type_key: row.get(0)?,
            app_id: row.get(1)?,
            app_name: row.get(2)?,
            updated_at: row.get(3)?,
        })
    }
}

impl Db {
    /// Consolidate extension preferences without touching unrelated formats.
    /// A stable secondary sort resolves ties in the old seconds-only timestamps.
    pub(crate) fn merge_default_apps(
        &self,
        key_for: impl Fn(&str) -> String,
        mut installed: impl FnMut(&str) -> bool,
    ) -> Result<()> {
        self.run(|conn| {
            let rows: Vec<DefaultApp> =
                DefaultApp::select_all(conn, "ORDER BY updated_at DESC, type_key", [])
                    .ctx("Unable to read saved applications")?;
            let mut groups = BTreeMap::<String, Vec<DefaultApp>>::new();
            for row in rows {
                groups
                    .entry(key_for(&row.file_type_key))
                    .or_default()
                    .push(row);
            }
            groups.retain(|key, rows| {
                !key.is_empty() && (rows.len() > 1 || rows[0].file_type_key != *key)
            });
            if groups.is_empty() {
                return Ok(());
            }
            let action = "Unable to merge saved applications";
            with_tx(conn, action, |tx| {
                for (key, rows) in groups {
                    for row in &rows {
                        tx.execute(
                            "DELETE FROM default_apps WHERE type_key = ?1",
                            [&row.file_type_key],
                        )
                        .ctx(action)?;
                    }
                    // Preserve an unavailable preference if there is no installed
                    // alternative. Open falls back to the desktop in that case.
                    let chosen = rows
                        .iter()
                        .find(|row| installed(&row.app_id))
                        .unwrap_or(&rows[0]);
                    DefaultApp::insert_row(
                        tx,
                        "INSERT",
                        params![key, chosen.app_id, chosen.app_name, chosen.updated_at],
                    )
                    .ctx(action)?;
                }
                Ok(())
            })
        })
    }

    /// The app remembered for `key`, trimmed, as it was saved.
    pub fn default_app(&self, key: &str) -> Result<Option<DefaultApp>> {
        self.run(|conn| {
            DefaultApp::select_one(conn, "WHERE type_key = ?1", [key.trim()])
                .ctx("Unable to read open-with default")
        })
    }

    /// Remembers an app for `key`, replacing any other. Every value is
    /// trimmed and none may be blank.
    pub fn set_default_app(&self, key: &str, app_id: &str, app_name: &str) -> Result<()> {
        let values = [key, app_id, app_name].map(str::trim);
        if values.iter().any(|value| value.is_empty()) {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "Unable to save an incomplete open-with default.",
            ));
        }

        let [key, app_id, app_name] = values;
        self.run(|conn| {
            DefaultApp::insert_row(
                conn,
                "INSERT OR REPLACE",
                params![key, app_id, app_name, now_secs()],
            )
            .ctx("Unable to save open-with default")?;
            Ok(())
        })
    }

    /// Forgets the app for `key`, trimmed. A blank or unknown key is ignored.
    pub fn clear_default_app(&self, key: &str) -> Result<()> {
        let key = key.trim();
        if key.is_empty() {
            return Ok(());
        }

        self.run(|conn| {
            conn.execute("DELETE FROM default_apps WHERE type_key = ?1", [key])
                .ctx("Unable to clear open-with default")?;
            Ok(())
        })
    }
}
