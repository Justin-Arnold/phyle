//! The app each file type opens with by default, keyed by the file type's
//! key (such as `ext:txt`).

use rusqlite::{params, Row};
use serde::Serialize;

use super::query::{Context, Record};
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
    /// The app remembered for `key`. The key is matched as given, untrimmed.
    pub fn default_app(&self, key: &str) -> Result<Option<DefaultApp>> {
        self.run(|conn| {
            DefaultApp::select_one(conn, "WHERE type_key = ?1", [key])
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
