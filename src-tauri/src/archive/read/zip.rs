//! The zip reader.

use std::fs::File;
use std::path::Path;

use zip::read::ZipFile;
use zip::ZipArchive;

use super::{Item, Reader, Scope, Walk};
use crate::archive::entry::{dos_seconds, tidy};
use crate::archive::error;
use crate::archive::PackFormat;
use crate::error::{Error, Result};
use crate::model::EntryKind;

/// The file-type bits of a Unix mode, and their value for a symbolic link.
const TYPE_BITS: u32 = 0o170000;
const LINK_TYPE: u32 = 0o120000;

pub(super) struct ZipReader<'a> {
    file: &'a Path,
    archive: ZipArchive<File>,
}

impl<'a> ZipReader<'a> {
    pub(super) fn open(file: &'a Path, scope: Scope) -> Result<Self> {
        let action = match scope {
            Scope::Entry => "Unable to open archive",
            Scope::Whole => "Unable to open zip archive",
        };
        let handle = File::open(file).map_err(|error| Error::io(action, file, error))?;
        let archive = ZipArchive::new(handle)
            .map_err(|error| error::from_zip("Unable to read zip archive", file, error))?;

        Ok(Self { file, archive })
    }
}

impl Reader for ZipReader<'_> {
    fn read(&mut self, walk: &mut dyn Walk) -> Result<()> {
        for index in 0..self.archive.len() {
            walk.ahead()?;
            let mut entry = self.archive.by_index(index).map_err(|error| {
                error::from_zip("Unable to read zip archive entry", self.file, error)
            })?;
            let item = describe(&entry);

            if walk.entry(&item, &mut entry)?.is_break() {
                break;
            }
        }

        Ok(())
    }
}

fn describe(entry: &ZipFile<'_>) -> Item {
    let enclosed = entry.enclosed_name().map(Path::to_path_buf);
    let is_link = entry
        .unix_mode()
        .is_some_and(|mode| mode & TYPE_BITS == LINK_TYPE);
    let kind = if is_link {
        EntryKind::Symlink
    } else if entry.is_dir() {
        EntryKind::Directory
    } else {
        EntryKind::File
    };

    Item {
        format: PackFormat::Zip,
        stored: entry.name().to_string(),
        safe: enclosed
            .as_deref()
            .and_then(|path| tidy(&path.to_string_lossy())),
        enclosed,
        kind,
        size: entry.size(),
        modified_at: dos_seconds(entry.last_modified()),
        mode: entry.unix_mode(),
        anti: false,
    }
}
