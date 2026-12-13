//! Open files on a share: one read ahead a piece at a time, and one written
//! with its writes pipelined by `smb2`.

use async_trait::async_trait;
use bytes::Bytes;
use smb2::{FileReader, FileWriter};

use super::connect::smb_error;
use crate::error::{Error, ErrorKind, Result};
use crate::provider::read_ahead::{self, ReadAhead};
use crate::provider::WriteFile;

/// How much one read asks for. With [`MOST_IN_FLIGHT`] of them, a read of a
/// big file on the NAS kept 264 to 287 MB/s in the spike.
const PIECE: u32 = 1 << 20;

/// The most reads one file keeps in flight.
const MOST_IN_FLIGHT: usize = 8;

/// An open file's pieces. The handle is closed when the last read in flight
/// is done with it.
pub struct Pieces {
    file: FileReader,
    uri: String,
}

/// A file open for reading, read ahead while reads follow on.
pub type Reader = ReadAhead<Pieces>;

impl Pieces {
    pub fn reader(file: FileReader, uri: String) -> Reader {
        ReadAhead::new(
            Self {
                file,
                uri: uri.clone(),
            },
            uri,
            MOST_IN_FLIGHT,
        )
    }
}

#[async_trait]
impl read_ahead::Pieces for Pieces {
    fn piece_len(&self) -> u32 {
        PIECE
    }

    async fn read_at(&self, offset: u64, len: u32) -> Result<Bytes> {
        self.file
            .read_at(offset, u64::from(len))
            .await
            .map(Bytes::from)
            .map_err(|error| smb_error(ErrorKind::RemoteFailed, &error).at(&self.uri))
    }
}

/// A file being written.
pub struct Writer {
    file: Option<FileWriter>,
    uri: String,
}

impl Writer {
    pub fn new(file: FileWriter, uri: String) -> Self {
        Self {
            file: Some(file),
            uri,
        }
    }

    fn closed(&self) -> Error {
        Error::new(ErrorKind::RemoteFailed, "The file is already closed.").at(&self.uri)
    }
}

#[async_trait]
impl WriteFile for Writer {
    async fn write(&mut self, bytes: Bytes) -> Result<()> {
        let closed = self.closed();
        let file = self.file.as_mut().ok_or(closed)?;
        file.write_chunk(&bytes)
            .await
            .map_err(|error| smb_error(ErrorKind::RemoteFailed, &error).at(&self.uri))
    }

    async fn close(&mut self) -> Result<u64> {
        let file = self.file.take().ok_or_else(|| self.closed())?;
        file.finish()
            .await
            .map_err(|error| smb_error(ErrorKind::RemoteFailed, &error).at(&self.uri))
    }

    async fn abort(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = file.abort().await;
        }
    }
}
