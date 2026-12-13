//! The zip writer: deflated entries carrying their Unix permission bits,
//! with files password-protected when asked.

use std::cell::Cell;
use std::fs::{File, Metadata};
use std::io::{self, Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::rc::Rc;

use zip::unstable::write::FileOptionsExt;
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::{PackOptions, Sink, Writer};
use crate::archive::entry::{dos_stamp, stored_name};
use crate::archive::error;
use crate::archive::progress::Meter;
use crate::archive::PackLevel;
use crate::error::{Error, Result};

/// Files from this size up get zip64 sizes. zip won't write past 4 GiB
/// without them, and deflate can grow a file that doesn't compress, so I
/// leave some room under the limit.
const LARGE_FILE: u64 = u32::MAX as u64 - (64 << 20);

pub(super) struct ZipSink {
    zip: ZipWriter<Output>,
    level: PackLevel,
    password: Option<String>,
    given_up: Rc<Cell<bool>>,
}

/// The archive file, which throws writes away once the archive is given up.
/// A dropped zip writer still finishes the archive, and with a password that
/// meant writing out the whole entry it held in memory.
struct Output {
    file: File,
    given_up: Rc<Cell<bool>>,
    /// Where the writer is, kept here once the archive is given up.
    at: Option<u64>,
}

impl Output {
    /// Moves the kept place, which starts where the file is.
    fn move_to(&mut self, to: impl FnOnce(u64) -> u64) -> io::Result<u64> {
        let from = match self.at {
            Some(at) => at,
            None => self.file.stream_position()?,
        };
        let at = to(from);
        self.at = Some(at);
        Ok(at)
    }
}

impl Write for Output {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if !self.given_up.get() {
            return self.file.write(buffer);
        }
        self.move_to(|at| at.saturating_add(buffer.len() as u64))?;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if self.given_up.get() {
            return Ok(());
        }
        self.file.flush()
    }
}

impl Seek for Output {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        if !self.given_up.get() {
            return self.file.seek(position);
        }
        // The zip writer only asks where it is and goes back to a place it was.
        match position {
            SeekFrom::Start(offset) => self.move_to(|_| offset),
            SeekFrom::Current(delta) => self.move_to(|at| at.saturating_add_signed(delta)),
            SeekFrom::End(_) => Err(io::Error::other("The archive was given up.")),
        }
    }
}

impl ZipSink {
    pub(super) fn create(destination: &Path, options: &PackOptions) -> Result<Self> {
        let file = File::create(destination)
            .map_err(|error| Error::io("Unable to create zip archive", destination, error))?;
        let given_up = Rc::new(Cell::new(false));
        let output = Output {
            file,
            given_up: given_up.clone(),
            at: None,
        };

        Ok(Self {
            zip: ZipWriter::new(output),
            level: options.compression_level,
            password: options.password.clone(),
            given_up,
        })
    }

    fn options(&self, metadata: &Metadata, password: Option<&str>) -> FileOptions {
        let mut options = FileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .compression_level(Some(self.level.deflate()))
            .large_file(metadata.len() >= LARGE_FILE);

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

// Dropped unfinished, the archive is given up and its stage removed.
impl Drop for ZipSink {
    fn drop(&mut self) {
        self.given_up.set(true);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::backend::scratch::Scratch;
    use crate::error::ErrorKind;

    /// `len` bytes that don't compress.
    fn noise(len: usize) -> Vec<u8> {
        let mut state = 0x2545_f491_4f6c_dd1d_u64;
        (0..len)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                state.to_le_bytes()[0]
            })
            .collect()
    }

    #[test]
    fn a_password_zip_given_up_mid_file_writes_nothing_more() {
        let root = Scratch::new("zip-given-up");
        let source = root.join("data.bin");
        fs::write(&source, noise(4 << 20)).expect("write the source");
        let destination = root.join("out.zip");
        let options = PackOptions {
            password: Some("secret".to_string()),
            ..PackOptions::default()
        };
        let mut sink = ZipSink::create(&destination, &options).expect("create the archive");
        let mut report = |_| {};
        let mut reads = 0;
        // Stops after a few 64 KiB reads, which the password holds in memory.
        let mut stop = || {
            reads += 1;
            reads > 8
        };
        let mut meter = Meter::new(&mut report, &mut stop);
        let metadata = fs::metadata(&source).expect("read the source");

        let error = sink
            .add_file(&mut meter, &source, Path::new("data.bin"), &metadata)
            .unwrap_err();
        drop(sink);

        assert_eq!(error.kind, ErrorKind::Cancelled);
        let written = fs::metadata(&destination).expect("stat the archive").len();
        assert!(written < 4096, "the dropped archive wrote {written} bytes");
    }
}
