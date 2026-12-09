//! The app's settings, the main window's size and the UI's keyed
//! preferences, each a JSON value in the `meta` table.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::query::{get_json, put_json, Slot};
use super::{now_secs, Db};
use crate::error::Result;

pub(super) const SETTINGS: Slot = Slot {
    key: "app:settings",
    noun: "app settings",
};

pub(super) const WINDOW: Slot = Slot {
    key: "window:size",
    noun: "window dimensions",
};

/// A preference the UI loads and saves whole by its key. Only these keys
/// can be reached that way; the app's other stored values each have their
/// own command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, specta::Type)]
pub enum PrefKey {
    /// The new UI's settings.
    #[serde(rename = "ui:settings")]
    UiSettings,
    /// The new UI's session: its tabs, layout and workspaces.
    #[serde(rename = "ui:session")]
    UiSession,
    /// Which UI the window opens: `"old"` or `"next"`.
    #[serde(rename = "ui:choice")]
    UiChoice,
}

impl PrefKey {
    fn slot(self) -> Slot {
        match self {
            Self::UiSettings => Slot {
                key: "ui:settings",
                noun: "UI settings",
            },
            Self::UiSession => Slot {
                key: "ui:session",
                noun: "UI session",
            },
            Self::UiChoice => Slot {
                key: "ui:choice",
                noun: "UI choice",
            },
        }
    }
}

const MIN_WIDTH: f64 = 960.0;
const MIN_HEIGHT: f64 = 640.0;
const MAX_SIDE: f64 = 10000.0;

#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct WindowSize {
    pub width: f64,
    pub height: f64,
    pub saved_at: i64,
}

impl WindowSize {
    /// A window size measured now.
    pub fn now(width: f64, height: f64) -> Self {
        Self {
            width,
            height,
            saved_at: now_secs(),
        }
    }

    /// The size rounded and kept within 960×640 and 10000×10000, stamped now
    /// if it has no time of its own. `None` if a side is not a finite number.
    pub(super) fn tidied(self) -> Option<Self> {
        if !self.width.is_finite() || !self.height.is_finite() {
            return None;
        }

        Some(Self {
            width: self.width.round().clamp(MIN_WIDTH, MAX_SIDE),
            height: self.height.round().clamp(MIN_HEIGHT, MAX_SIDE),
            saved_at: if self.saved_at > 0 {
                self.saved_at
            } else {
                now_secs()
            },
        })
    }
}

impl Db {
    /// The saved settings, whatever JSON the UI last saved.
    pub fn settings(&self) -> Result<Option<Value>> {
        self.run(|conn| get_json(conn, &SETTINGS))
    }

    /// Replaces the saved settings whole.
    pub fn save_settings(&self, settings: Value) -> Result<()> {
        self.run(|conn| put_json(conn, &SETTINGS, &settings))
    }

    /// The JSON saved under `key`, whatever the UI last saved there.
    pub fn pref(&self, key: PrefKey) -> Result<Option<Value>> {
        self.run(|conn| get_json(conn, &key.slot()))
    }

    /// Replaces what is saved under `key` whole.
    pub fn save_pref(&self, key: PrefKey, value: Value) -> Result<()> {
        self.run(|conn| put_json(conn, &key.slot(), &value))
    }

    /// The saved window size, tidied again as it is read.
    pub fn window_size(&self) -> Result<Option<WindowSize>> {
        let saved: Option<WindowSize> = self.run(|conn| get_json(conn, &WINDOW))?;
        Ok(saved.and_then(WindowSize::tidied))
    }

    /// Saves the window size, tidied. A size that is not finite is skipped
    /// without an error, keeping the one saved before.
    pub fn save_window_size(&self, size: WindowSize) -> Result<()> {
        let Some(size) = size.tidied() else {
            return Ok(());
        };

        self.run(|conn| put_json(conn, &WINDOW, &size))
    }
}
