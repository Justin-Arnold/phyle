//! The zip writer: deflated entries carrying their Unix permission bits,
//! with files password-protected when asked.

use std::fs::{File, Metadata};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use zip::unstable::write::FileOptionsExt;
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::{PackOptions, Sink, Writer};
use crate::archive::entry::{dos_stamp, stored_name};
use crate::archive::error;
use crate::archive::progress::Meter;
use crate::archive::PackLevel;
use crate::error::{Error, Result};

pub(super) struct ZipSink {
    zip: ZipWriter<File>,
    level: PackLevel,
    password: Option<String>,
}

impl ZipSink {
    pub(super) fn create(destination: &Path, options: &PackOptions) -> Result<Self> {
        let file = File::create(destination)
            .map_err(|error| Error::io("Unable to create zip archive", destination, error))?;

        Ok(Self {
            zip: ZipWriter::new(file),
            level: options.compression_level,
            password: options.password.clone(),
        })
    }

    fn options(&self, metadata: &Metadata, password: Option<&str>) -> FileOptions {
        let mut options = FileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(self.level.deflate()));

        if let Some(password) = password {
            options = options.with_deprecated_encryption(password.as_bytes());
        }

        if let Some(stamp) = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|since| dos_stamp(since.as_secs()))
        {
            options = options.last_modified_time(stamp);
        }

        options.unix_permissions(metadata.permissions().mode())
    }
}

fn entry_name(name: &Path) -> Result<String> {
    Ok(stored_name(name, "zip")?.to_string_lossy().into_owned())
}

impl Sink for ZipSink {
    fn add_dir(
        &mut self,
        _: &mut Meter<'_>,
        source: &Path,
        name: &Path,
        metadata: &Metadata,
    ) -> Result<()> {
        let mut name = entry_name(name)?;

        if !name.ends_with('/') {
            name.push('/');
        }

        let options = self.options(metadata, None);
        self.zip.add_directory(name, options).map_err(|error| {
            error::from_zip("Unable to add directory to zip archive", source, error)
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
        let mut file = File::open(source)
            .map_err(|error| Error::io("Unable to open archive source file", source, error))?;
        let options = self.options(metadata, self.password.as_deref());

        self.zip
            .start_file(name, options)
            .map_err(|error| error::from_zip("Unable to add file to zip archive", source, error))?;
        meter.pump(&mut file, &mut self.zip, source, metadata.len())
    }
}

impl Writer for ZipSink {
    fn finish(mut self: Box<Self>, destination: &Path) -> Result<()> {
        self.zip
            .finish()
            .map(|_| ())
            .map_err(|error| error::from_zip("Unable to finish zip archive", destination, error))
    }
}
