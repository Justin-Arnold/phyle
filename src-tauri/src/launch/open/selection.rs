//! One immutable selection for both app discovery and launch.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Item, LocalCopy};
use crate::error::{Error, ErrorKind, Result};
use crate::launch::{desktop_entry::DesktopEntry, file_types::FileType};
use crate::location::Location;

#[derive(Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRequest {
    pub paths: Vec<String>,
    pub app_id: String,
    pub remember: bool,
    pub confirmed: Option<LaunchConfirmation>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct LaunchConfirmation {
    pub app_id: String,
    pub app_name: String,
    pub count: usize,
}

pub(super) struct Selection {
    pub items: Vec<Item>,
    pub format: FileType,
}

impl Selection {
    pub fn read(paths: Vec<String>) -> Result<Self> {
        let items = paths
            .into_iter()
            .map(Item::new)
            .collect::<Result<Vec<_>>>()?;
        let mut types = items.iter().map(|item| {
            if let Location::Local(path) = &item.location {
                let info = std::fs::metadata(path)
                    .map_err(|err| Error::io("Unable to read file", path, err))?;
                if !info.is_file() {
                    return Err(
                        Error::new(ErrorKind::NotAFile, "Select files only.").at(&item.path)
                    );
                }
            }
            Ok(item.selection_type())
        });
        let format = types
            .next()
            .ok_or_else(|| Error::new(ErrorKind::InvalidInput, "Select a file to open."))??;
        for other in types {
            if !format.matches(&other?) {
                return Err(mixed());
            }
        }
        Ok(Self { items, format })
    }

    /// A filename was all we had for virtual items in the menu. Check
    /// the actual copies as a group before launching any of them.
    pub fn verify_copies(&self, copies: &[LocalCopy]) -> Result<()> {
        if copies.len() > 1 {
            for (item, copy) in self.items.iter().zip(copies) {
                if !matches!(item.location, Location::Local(_))
                    && !self.format.matches(&FileType::of_file(&copy.path))
                {
                    return Err(mixed().at(&item.path));
                }
            }
        }
        Ok(())
    }
}

fn mixed() -> Error {
    Error::new(
        ErrorKind::InvalidInput,
        "Select files of one recognised format to use Open With.",
    )
}

pub(super) fn needs_confirmation(
    entry: &DesktopEntry,
    files: usize,
    approved: Option<&LaunchConfirmation>,
) -> Option<LaunchConfirmation> {
    if files < 10 || entry.accepts_many() {
        return None;
    }
    let required = LaunchConfirmation {
        app_id: entry.id.clone(),
        app_name: entry.name.clone(),
        count: files,
    };
    (Some(&required) != approved).then_some(required)
}

/// Stop on the first failure. The prefix that opened still needs save-back.
pub(super) fn dispatch(
    copies: Vec<LocalCopy>,
    together: bool,
    mut launch: impl FnMut(&[&Path]) -> Result<()>,
    mut opened: impl FnMut(LocalCopy),
) -> Result<()> {
    let count = copies.len();
    if together {
        let paths = copies
            .iter()
            .map(|copy| copy.path.as_path())
            .collect::<Vec<_>>();
        launch(&paths)?;
        copies.into_iter().for_each(opened);
    } else {
        for (index, copy) in copies.into_iter().enumerate() {
            if let Err(mut error) = launch(&[&copy.path]) {
                if count > 1 {
                    error.message = format!(
                        "Opened {index} of {count} files. Stopped at {}. {}",
                        copy.path.display(),
                        error.message
                    );
                }
                return Err(error);
            }
            opened(copy);
        }
    }
    Ok(())
}
