//! Choosing an app: the installed apps that can open a file type, ranked,
//! and opening a file with one of them or with the desktop's default.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::db::DefaultApp;
use crate::error::{Error, ErrorKind, Result};

use super::desktop_entry::DesktopEntry;
use super::file_types::FileType;
use super::xdg;

/// What the open-with dialog shows for a file.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppChoices {
    pub file_type: FileType,
    pub apps: Vec<AppChoice>,
    pub remembered_app_id: Option<String>,
    pub system_default_app_id: Option<String>,
}

/// One app in the open-with dialog.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppChoice {
    pub id: String,
    pub name: String,
    pub description: String,
    pub desktop_file: String,
    pub is_system_default: bool,
    pub is_remembered_default: bool,
}

impl AppChoice {
    /// Sort rank: the remembered default, then the system default, then
    /// the rest.
    fn rank(&self) -> u8 {
        if self.is_remembered_default {
            0
        } else if self.is_system_default {
            1
        } else {
            2
        }
    }
}

impl AppChoices {
    /// The choices for the local file at `path`.
    pub fn for_file(path: &Path, remembered: Option<DefaultApp>) -> Self {
        Self::for_type(FileType::of_file(path), remembered)
    }

    /// The choices for files of `file_type`, with the app remembered for it.
    pub fn for_type(file_type: FileType, remembered: Option<DefaultApp>) -> Self {
        let remembered_app_id = remembered.map(|app| app.app_id);
        let system_default_app_id = xdg::default_app_for(&file_type.mime_type);
        let apps = ranked(
            &file_type,
            remembered_app_id.as_deref(),
            system_default_app_id.as_deref(),
        );

        Self {
            file_type,
            apps,
            remembered_app_id,
            system_default_app_id,
        }
    }
}

/// The apps that handle `file_type` (or every listed app when none does),
/// plus the two defaults, each once, ranked and then sorted by name.
fn ranked(
    file_type: &FileType,
    remembered: Option<&str>,
    system_default: Option<&str>,
) -> Vec<AppChoice> {
    let installed = DesktopEntry::installed();
    let by_id = installed
        .iter()
        .map(|entry| (entry.id.as_str(), entry))
        .collect::<HashMap<_, _>>();
    let mut candidates = installed
        .iter()
        .filter(|entry| entry.handles(&file_type.mime_type))
        .collect::<Vec<_>>();

    if candidates.is_empty() {
        candidates = installed.iter().filter(|entry| !entry.unlisted).collect();
    }

    candidates.extend(
        [remembered, system_default]
            .into_iter()
            .flatten()
            .filter_map(|id| by_id.get(id).copied()),
    );

    let mut seen = HashSet::new();
    let mut apps = candidates
        .into_iter()
        .filter(|entry| seen.insert(entry.id.as_str()))
        .map(|entry| {
            let is_system_default = system_default == Some(entry.id.as_str());
            let is_remembered_default = remembered == Some(entry.id.as_str());
            let description = if is_remembered_default {
                "Remembered default".to_string()
            } else if is_system_default {
                "System default".to_string()
            } else if entry.handles(&file_type.mime_type) {
                format!("Supports {}", file_type.label)
            } else {
                "Application".to_string()
            };

            AppChoice {
                id: entry.id.clone(),
                name: entry.name.clone(),
                description,
                desktop_file: entry.file.to_string_lossy().into_owned(),
                is_system_default,
                is_remembered_default,
            }
        })
        .collect::<Vec<_>>();

    apps.sort_by(|left, right| {
        left.rank()
            .cmp(&right.rank())
            .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
    });
    apps
}

/// Opens `path` with the remembered app, or with the desktop's default when
/// there is none or it fails.
pub fn open_in_default(path: &Path, remembered: Option<DefaultApp>) -> Result<()> {
    if let Some(remembered) = remembered {
        if open_in_app(path, &remembered.app_id).is_ok() {
            return Ok(());
        }
    }

    tauri_plugin_opener::open_path(path, None::<&str>).map_err(|error| {
        Error::new(
            ErrorKind::Launch,
            format!("Unable to open item with the default app: {error}"),
        )
        .at(path.to_string_lossy())
    })
}

/// Opens `path` with the installed app `app_id`.
pub fn open_in_app(path: &Path, app_id: &str) -> Result<()> {
    let app_id = app_id.trim();
    let launch_error =
        |message: &str| Error::new(ErrorKind::Launch, message).at(path.to_string_lossy());

    if app_id.is_empty() {
        return Err(launch_error("Choose an app to open this file."));
    }

    let entry = DesktopEntry::installed()
        .into_iter()
        .find(|entry| entry.id == app_id)
        .ok_or_else(|| launch_error("The selected app is no longer available."))?;
    let command = entry.command_for(path);
    let Some((program, args)) = command.split_first() else {
        return Err(Error::new(
            ErrorKind::Launch,
            "The selected app does not provide a valid launch command.",
        )
        .at(entry.file.to_string_lossy()));
    };

    Command::new(program)
        .args(args)
        .spawn()
        .map(|_| ())
        .map_err(|error| {
            Error::new(
                ErrorKind::Launch,
                format!("Unable to open with {}: {error}", entry.name),
            )
            .at(path.to_string_lossy())
        })
}

#[cfg(test)]
mod tests;
