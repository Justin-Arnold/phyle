//! Choosing an app: the installed apps that can open a file type, ranked,
//! and opening a file with one of them or with the desktop's default.

use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

use gio::prelude::*;
use serde::Serialize;

use crate::db::DefaultApp;
use crate::error::{Error, ErrorKind, Result};

use super::desktop_entry::DesktopEntry;
use super::file_types::FileType;

/// What the open-with dialog shows for a file.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppChoices {
    pub file_type: FileType,
    pub apps: Vec<AppChoice>,
    pub other_apps: Vec<AppChoice>,
    pub has_saved_default: bool,
    pub remembered_app_id: Option<String>,
    pub system_default_app_id: Option<String>,
}

/// One app in the open-with dialog.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AppChoice {
    pub id: String,
    pub name: String,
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
    pub fn for_type(file_type: FileType, remembered: Option<DefaultApp>) -> Self {
        let mut handlers = HashSet::new();
        let mut system = None;
        let mut types = vec![file_type.mime_type.as_str()];
        if file_type.mime_type == "video/matroska" {
            types.push("video/x-matroska");
        }
        for mime in types {
            system = system.or_else(|| {
                gio::AppInfo::default_for_type(mime, false)
                    .and_then(|app| app.id())
                    .map(|id| id.to_string())
            });
            let matches = gio::AppInfo::recommended_for_type(mime)
                .into_iter()
                .chain(gio::AppInfo::all_for_type(mime));
            handlers.extend(matches.filter_map(|app| app.id().map(|id| id.to_string())));
        }

        Self::ranked(
            file_type,
            DesktopEntry::installed(),
            &handlers,
            remembered.map(|app| app.app_id),
            system,
        )
    }

    fn ranked(
        file_type: FileType,
        installed: Vec<DesktopEntry>,
        handlers: &HashSet<String>,
        remembered: Option<String>,
        system: Option<String>,
    ) -> Self {
        let mut apps = Vec::new();
        let mut other_apps = Vec::new();
        for entry in installed {
            let is_remembered_default = remembered.as_ref() == Some(&entry.id);
            let is_system_default = system.as_ref() == Some(&entry.id);
            if entry.unlisted && !is_remembered_default && !is_system_default {
                continue;
            }
            let recommended = is_remembered_default
                || is_system_default
                || handlers.contains(&entry.id)
                || entry.handles(&file_type.mime_type);
            let choice = AppChoice {
                id: entry.id,
                name: entry.name,
                is_system_default,
                is_remembered_default,
            };
            if recommended {
                apps.push(choice);
            } else {
                other_apps.push(choice);
            }
        }
        // Installed entries already have a stable alphabetical order.
        apps.sort_by_key(AppChoice::rank);
        let has_saved_default = remembered.is_some();
        let remembered_app_id = remembered.filter(|_| apps.iter().any(|a| a.is_remembered_default));
        let system_default_app_id = system.filter(|_| apps.iter().any(|a| a.is_system_default));
        Self {
            file_type,
            apps,
            other_apps,
            has_saved_default,
            remembered_app_id,
            system_default_app_id,
        }
    }
}

/// Opens `path` with the remembered app, or with the desktop's default when
/// there is none or it fails. With no default app it's a `NoDefaultApp`
/// error, so the window can ask which app to use.
pub fn open_in_default(path: &Path, remembered: Option<DefaultApp>) -> Result<()> {
    if let Some(remembered) = remembered {
        if open_in_app(path, &remembered.app_id).is_ok() {
            return Ok(());
        }
    }

    // GIO picks the app the way GNOME does, falling back to a parent type
    // (a log file opens as text). I can't use xdg-open for this: under
    // Hyprland it runs the app in the foreground, so its exit code only
    // comes once the app closes.
    let file = gio::File::for_path(path);
    let app = file
        .query_default_handler(gio::Cancellable::NONE)
        .map_err(|error| not_opened(path, &error))?;
    app.launch(&[file], gio::AppLaunchContext::NONE)
        .map_err(|error| {
            Error::new(
                ErrorKind::Launch,
                format!("Unable to open item with {}: {error}", app.name()),
            )
            .at(path.to_string_lossy())
        })
}

/// Whether the desktop has an app for a file named `name`, going by the
/// name alone, as for a remote file not yet downloaded.
pub fn has_default_for_name(name: &str) -> bool {
    let (content_type, _) = gio::content_type_guess(Some(name), &[]);
    gio::AppInfo::default_for_type(&content_type, false).is_some()
}

/// The error for an item with no app to open it.
pub fn no_default_app(path: &str) -> Error {
    Error::new(
        ErrorKind::NoDefaultApp,
        "No app is set to open this kind of file.",
    )
    .at(path)
}

/// What GIO's failure to find an app means: none for the type, or the file
/// couldn't be read.
fn not_opened(path: &Path, error: &gio::glib::Error) -> Error {
    if error.matches(gio::IOErrorEnum::NotSupported) {
        return no_default_app(&path.to_string_lossy());
    }
    Error::new(
        ErrorKind::Launch,
        format!("Unable to open item with the default app: {error}"),
    )
    .at(path.to_string_lossy())
}

/// Opens `path` with the installed app `app_id`.
pub fn open_in_app(path: &Path, app_id: &str) -> Result<()> {
    let app_id = app_id.trim();
    let launch_error =
        |message: &str| Error::new(ErrorKind::Launch, message).at(path.to_string_lossy());

    if app_id.is_empty() {
        return Err(launch_error("Choose an app to open this file."));
    }

    let entry = DesktopEntry::by_id(app_id)
        .ok_or_else(|| launch_error("The selected app is no longer available."))?;
    launch(&entry, &[path])
}

pub(super) fn launch(entry: &DesktopEntry, paths: &[&Path]) -> Result<()> {
    let command = entry.command_for(paths);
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
            .at(paths[0].to_string_lossy())
        })
}

#[cfg(test)]
mod tests;
