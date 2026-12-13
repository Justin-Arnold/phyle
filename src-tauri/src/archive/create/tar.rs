//! The tar writer, for plain tars and gzip- or zstd-compressed ones alike.

use std::fs::{File, Metadata};
use std::io::{self, Write};
use std::path::Path;

use flate2::write::GzEncoder;

use super::{Sink, Writer};
use crate::archive::entry::stored_name;
use crate::archive::error;
use crate::archive::progress::Meter;
use crate::archive::{PackFormat, PackLevel};
use crate::error::{Error, Result};

type ZstdEncoder = zstd::stream::write::Encoder<'static, File>;

/// The stream under a tar: the archive file, or a compressor writing to it.
enum Stream {
    Plain(File),
    Gzip(GzEncoder<File>),
    Zstd(ZstdEncoder),
}

impl Write for Stream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        match self {
            Self::Plain(file) => file.write(buffer),
            Self::Gzip(encoder) => encoder.write(buffer),
            Self::Zstd(encoder) => encoder.write(buffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Self::Plain(file) => file.flush(),
            Self::Gzip(encoder) => encoder.flush(),
            Self::Zstd(encoder) => encoder.flush(),
        }
    }
}

impl Stream {
    /// Ends the compressed stream, if there is one.
    fn finish(self, destination: &Path) -> Result<()> {
        let ended = match self {
            Self::Plain(_) => return Ok(()),
            Self::Gzip(encoder) => encoder
                .finish()
                .map_err(|error| ("Unable to finish gzip archive", error)),
            Self::Zstd(encoder) => encoder
                .finish()
                .map_err(|error| ("Unable to finish zstd archive", error)),
        };

        ended
            .map(drop)
            .map_err(|(action, error)| error::from_io(action, destination, error))
    }
}

pub(super) struct TarSink {
    tar: tar::Builder<Stream>,
}

impl TarSink {
    pub(super) fn create(destination: &Path, format: PackFormat, level: PackLevel) -> Result<Self> {
        let action = format!("Unable to create {} archive", &format.extension()[1..]);
        let file =
            File::create(destination).map_err(|error| Error::io(&action, destination, error))?;
        let stream = match format {
            PackFormat::TarGz => Stream::Gzip(GzEncoder::new(file, level.gzip())),
            PackFormat::TarZst => {
                Stream::Zstd(ZstdEncoder::new(file, level.zstd()).map_err(|error| {
                    error::from_io("Unable to start zstd encoder", destination, error)
                })?)
            }
            _ => Stream::Plain(file),
        };

        Ok(Self {
            tar: tar::Builder::new(stream),
        })
    }
}

impl Sink for TarSink {
    fn add_dir(
        &mut self,
        _: &mut Meter<'_>,
        source: &Path,
        name: &Path,
        _: &Metadata,
    ) -> Result<()> {
        let name = stored_name(name, "tar")?;

        self.tar.append_dir(&name, source).map_err(|error| {
            error::from_io("Unable to add directory to tar archive", source, error)
        })
    }

    fn add_file(
        &mut self,
        meter: &mut Meter<'_>,
        source: &Path,
        name: &Path,
        metadata: &Metadata,
    ) -> Result<()> {
        let name = stored_name(name, "tar")?;
        let file = File::open(source)
            .map_err(|error| Error::io("Unable to open archive source file", source, error))?;
        let mut header = tar::Header::new_gnu();
        header.set_metadata(metadata);
        header.set_size(metadata.len());
        header.set_cksum();

        self.tar
            .append_data(&mut header, name, meter.tap(file, source, metadata.len()))
            .map_err(|error| error::from_io("Unable to add file to tar archive", source, error))
    }
}

impl Writer for TarSink {
    fn finish(mut self: Box<Self>, destination: &Path) -> Result<()> {
        let unfinished = |error| error::from_io("Unable to finish tar archive", destination, error);

        self.tar.finish().map_err(unfinished)?;
        self.tar
            .into_inner()
            .map_err(unfinished)?
            .finish(destination)
    }
}
