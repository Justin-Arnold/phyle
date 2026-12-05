//! The tar reader, for plain tars and gzip- or zstd-compressed ones alike.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;

use super::{Item, Reader, Walk};
use crate::archive::entry::tidy;
use crate::archive::error;
use crate::archive::PackFormat;
use crate::error::{Error, Result};
use crate::model::EntryKind;

type Archive = tar::Archive<Box<dyn Read>>;

pub(super) struct TarReader<'a> {
    file: &'a Path,
    format: PackFormat,
    archive: Archive,
}

impl<'a> TarReader<'a> {
    /// Opens a tar file, through a gzip or zstd decoder when `format` has one.
    pub(super) fn open(file: &'a Path, format: PackFormat) -> Result<Self> {
        let handle =
            File::open(file).map_err(|error| Error::io("Unable to open archive", file, error))?;
        let stream: Box<dyn Read> = match format {
            PackFormat::TarGz => Box::new(GzDecoder::new(handle)),
            PackFormat::TarZst => {
                Box::new(zstd::stream::read::Decoder::new(handle).map_err(|error| {
                    error::from_io("Unable to read tar.zst archive", file, error)
                })?)
            }
            _ => Box::new(handle),
        };

        Ok(Self {
            file,
            format,
            archive: Archive::new(stream),
        })
    }
}

impl Reader for TarReader<'_> {
    fn read(&mut self, walk: &mut dyn Walk) -> Result<()> {
        let (file, format) = (self.file, self.format);
        let entries = self
            .archive
            .entries()
            .map_err(|error| error::from_io("Unable to read tar archive", file, error))?;

        for entry in entries {
            walk.ahead()?;
            let mut entry = entry
                .map_err(|error| error::from_io("Unable to read tar archive entry", file, error))?;
            let item = describe(&entry, format)?;

            if walk.entry(&item, &mut entry)?.is_break() {
                break;
            }
        }

        Ok(())
    }
}

fn describe(entry: &tar::Entry<'_, Box<dyn Read>>, format: PackFormat) -> Result<Item> {
    let stored = entry
        .path()
        .map_err(|error| error::from_io("Unable to read tar entry path", Path::new(""), error))?
        .to_string_lossy()
        .into_owned();
    let header = entry.header();
    let entry_type = header.entry_type();
    let kind = if entry_type.is_dir() {
        EntryKind::Directory
    } else if entry_type.is_symlink() {
        EntryKind::Symlink
    } else if entry_type.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    };

    Ok(Item {
        format,
        safe: tidy(&stored),
        stored,
        enclosed: None,
        kind,
        size: entry.size(),
        modified_at: header.mtime().ok(),
        mode: header.mode().ok(),
        anti: false,
    })
}
