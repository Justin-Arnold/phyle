//! The 7z writer: LZMA2, behind AES when a password is given.

use std::fs::{File, Metadata};
use std::path::Path;

use sevenz_rust2::encoder_options::{AesEncoderOptions, Lzma2Options};
use sevenz_rust2::{ArchiveEntry, ArchiveWriter, EncoderConfiguration, Password};

use super::{PackOptions, Sink, Writer};
use crate::archive::entry::stored_name;
use crate::archive::error;
use crate::archive::progress::Meter;
use crate::error::{Error, Result};

pub(super) struct SevenZSink {
    writer: ArchiveWriter<File>,
}

impl SevenZSink {
    pub(super) fn create(destination: &Path, options: &PackOptions) -> Result<Self> {
        let file = File::create(destination)
            .map_err(|error| Error::io("Unable to create 7z archive", destination, error))?;
        let mut writer = ArchiveWriter::new(file).map_err(|error| {
            error::from_sevenz("Unable to start 7z archive", destination, error)
        })?;
        writer.set_content_methods(methods(options));

        Ok(Self { writer })
    }
}

/// The coders each file's contents pass through.
fn methods(options: &PackOptions) -> Vec<EncoderConfiguration> {
    let compression = Lzma2Options::from_level(options.compression_level.lzma()).into();

    match options.password.as_deref() {
        Some(password) => vec![
            AesEncoderOptions::new(Password::from(password)).into(),
            compression,
        ],
        None => vec![compression],
    }
}

/// `entry`, marked so the archive calls it an ordinary item. sevenz-rust2
/// up to 0.20 writes the anti-item flag reversed: an entry with no data, a
/// folder or an empty file, that isn't marked comes out as an anti-item,
/// which other tools take for a deletion and skip. Marked, none are listed
/// as anti-items. The writer reads the flag only for entries without data.
fn plain(mut entry: ArchiveEntry) -> ArchiveEntry {
    entry.is_anti_item = true;
    entry
}

fn entry_name(name: &Path) -> Result<String> {
    Ok(stored_name(name, "7z")?.to_string_lossy().into_owned())
}

impl Sink for SevenZSink {
    fn add_dir(
        &mut self,
        _: &mut Meter<'_>,
        source: &Path,
        name: &Path,
        _: &Metadata,
    ) -> Result<()> {
        let entry = plain(ArchiveEntry::from_path(source, entry_name(name)?));

        self.writer
            .push_archive_entry::<&[u8]>(entry, None)
            .map(drop)
            .map_err(|error| {
                error::from_sevenz("Unable to add directory to 7z archive", source, error)
            })
    }

    fn add_file(
        &mut self,
        meter: &mut Meter<'_>,
        source: &Path,
        name: &Path,
        metadata: &Metadata,
    ) -> Result<()> {
        let name = entry_name(name)?;
        let file = File::open(source)
            .map_err(|error| Error::io("Unable to open archive source file", source, error))?;
        let entry = plain(ArchiveEntry::from_path(source, name));

        self.writer
            .push_archive_entry(entry, Some(meter.tap(file, source, metadata.len())))
            .map(drop)
            .map_err(|error| error::from_sevenz("Unable to add file to 7z archive", source, error))
    }
}

impl Writer for SevenZSink {
    fn finish(self: Box<Self>, destination: &Path) -> Result<()> {
        self.writer
            .finish()
            .map(drop)
            .map_err(|error| Error::io("Unable to finish 7z archive", destination, error))
    }
}
