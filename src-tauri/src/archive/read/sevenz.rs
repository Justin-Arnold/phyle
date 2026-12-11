//! The 7z reader. A scan lists entries from the archive's header; a read
//! decodes their contents.

use std::io;
use std::path::Path;

use sevenz_rust2::{Archive, ArchiveEntry, ArchiveReader, Password};

use super::{Flow, Item, Reader, Scope, Walk};
use crate::archive::entry::{sevenz_seconds, tidy};
use crate::archive::error;
use crate::archive::PackFormat;
use crate::error::Result;
use crate::model::EntryKind;

pub(super) struct SevenZReader<'a> {
    pub(super) file: &'a Path,
    pub(super) scope: Scope,
}

impl Reader for SevenZReader<'_> {
    fn read(&mut self, walk: &mut dyn Walk) -> Result<()> {
        let mut reader = ArchiveReader::open(self.file, Password::empty())
            .map_err(|error| error::from_sevenz("Unable to read 7z archive", self.file, error))?;
        let mut held = None;

        let outcome = reader.for_each_entries(|entry, contents| {
            let step = (|| -> Result<Flow> {
                walk.ahead()?;
                walk.entry(&describe(entry), contents)
            })();

            match step {
                Ok(flow) => Ok(flow.is_continue()),
                Err(failure) => {
                    held = Some(failure);
                    Err(error::sevenz_stop())
                }
            }
        });

        if let Some(failure) = held {
            return Err(failure);
        }

        let action = match self.scope {
            Scope::Entry => "Unable to extract 7z archive entry",
            Scope::Whole => "Unable to extract 7z archive",
        };
        outcome.map_err(|error| error::from_sevenz(action, self.file, error))
    }

    fn scan(&mut self, walk: &mut dyn Walk) -> Result<()> {
        let archive = Archive::open(self.file)
            .map_err(|error| error::from_sevenz("Unable to read 7z archive", self.file, error))?;

        for entry in &archive.files {
            walk.ahead()?;

            if walk.entry(&describe(entry), &mut io::empty())?.is_break() {
                break;
            }
        }

        Ok(())
    }
}

fn describe(entry: &ArchiveEntry) -> Item {
    // The anti-item flag, which marks a deletion in an update archive, is
    // ignored: sevenz-rust2 up to 0.20 writes it reversed, on every folder
    // and empty file, so archives Phyle made before read back whole, and
    // Phyle never applies update archives.
    Item {
        format: PackFormat::SevenZ,
        stored: entry.name().to_string(),
        enclosed: None,
        safe: tidy(entry.name()),
        kind: if entry.is_directory() {
            EntryKind::Directory
        } else {
            EntryKind::File
        },
        size: entry.size(),
        modified_at: sevenz_seconds(entry),
        mode: None,
    }
}
