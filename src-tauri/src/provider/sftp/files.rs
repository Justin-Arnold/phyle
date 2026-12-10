//! Open handles on the server: a folder being listed, a file being read
//! ahead, and a file being written with its writes in flight together.

use std::collections::VecDeque;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::Bytes;
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::rawsession::PendingWrite;
use russh_sftp::protocol::{SftpHandle, StatusCode};

use super::connect::Channel;
use super::sftp_error;
use crate::error::{ErrorKind, Result};
use crate::provider::read_ahead::{self, ReadAhead};
use crate::provider::WriteFile;

/// The most reads or writes one file keeps in flight.
const MOST_IN_FLIGHT: usize = 16;

/// Closes `handle` without waiting, for handles dropped unclosed. It runs
/// on the app's runtime, since a drop can happen on any thread.
fn close_later(channel: &Arc<Channel>, handle: SftpHandle) {
    let channel = channel.clone();
    tauri::async_runtime::spawn(async move {
        let _ = channel.raw.close(handle).await;
    });
}

/// A folder open for listing. Its handle is closed when it's dropped, so a
/// listing that stops early doesn't leave it open on the server.
pub struct OpenDir {
    channel: Arc<Channel>,
    handle: Option<SftpHandle>,
}

impl OpenDir {
    pub fn new(channel: Arc<Channel>, handle: SftpHandle) -> Self {
        Self {
            channel,
            handle: Some(handle),
        }
    }

    pub fn channel(&self) -> &Arc<Channel> {
        &self.channel
    }

    pub fn handle(&self) -> &SftpHandle {
        self.handle.as_ref().expect("an open folder has its handle")
    }

    /// Closes the folder and waits for the server.
    pub async fn close(mut self) {
        if let Some(handle) = self.handle.take() {
            let _ = self.channel.raw.close(handle).await;
        }
    }
}

impl Drop for OpenDir {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            close_later(&self.channel, handle);
        }
    }
}

/// An open file's pieces, read with SFTP reads. The handle is closed when
/// the last read in flight is done with it.
pub struct Pieces {
    channel: Arc<Channel>,
    handle: SftpHandle,
    uri: String,
}

/// A file open for reading, read ahead while reads follow on.
pub type Reader = ReadAhead<Pieces>;

impl Pieces {
    /// The reader for the open file `handle`.
    pub fn reader(channel: Arc<Channel>, handle: SftpHandle, uri: String) -> Reader {
        let uri_for_reader = uri.clone();
        ReadAhead::new(
            Self {
                channel,
                handle,
                uri,
            },
            uri_for_reader,
            MOST_IN_FLIGHT,
        )
    }
}

#[async_trait]
impl read_ahead::Pieces for Pieces {
    fn piece_len(&self) -> u32 {
        self.channel.read_len
    }

    async fn read_at(&self, offset: u64, len: u32) -> Result<Bytes> {
        match self
            .channel
            .raw
            .read(self.handle.clone(), offset, len)
            .await
        {
            Ok(data) => Ok(Bytes::from(data.data)),
            Err(SftpError::Status(status)) if status.status_code == StatusCode::Eof => {
                Ok(Bytes::new())
            }
            Err(error) => Err(sftp_error(ErrorKind::RemoteFailed, &error).at(&self.uri)),
        }
    }
}

impl Drop for Pieces {
    fn drop(&mut self) {
        close_later(&self.channel, self.handle.clone());
    }
}

/// A file open for writing, with up to [`MOST_IN_FLIGHT`] writes in flight.
/// A write the server refused fails the next `write` or the `close`.
pub struct Writer {
    channel: Arc<Channel>,
    handle: Option<SftpHandle>,
    uri: String,
    offset: u64,
    sent: VecDeque<PendingWrite>,
}

impl Writer {
    pub fn new(channel: Arc<Channel>, handle: SftpHandle, uri: String) -> Self {
        Self {
            channel,
            handle: Some(handle),
            uri,
            offset: 0,
            sent: VecDeque::new(),
        }
    }

    async fn settle_one(&mut self) -> Result<()> {
        if let Some(sent) = self.sent.pop_front() {
            sent.await
                .map_err(|error| sftp_error(ErrorKind::RemoteFailed, &error).at(&self.uri))?;
        }
        Ok(())
    }
}

#[async_trait]
impl WriteFile for Writer {
    async fn write(&mut self, bytes: Bytes) -> Result<()> {
        let handle = self.handle.clone().ok_or_else(|| {
            crate::error::Error::new(ErrorKind::RemoteFailed, "The file is already closed.")
                .at(&self.uri)
        })?;
        for piece in bytes.chunks(self.channel.write_len as usize) {
            while self.sent.len() >= MOST_IN_FLIGHT {
                self.settle_one().await?;
            }
            let sent = self
                .channel
                .raw
                .write_nowait(&handle, self.offset, piece)
                .map_err(|error| sftp_error(ErrorKind::RemoteFailed, &error).at(&self.uri))?;
            self.sent.push_back(sent);
            self.offset += piece.len() as u64;
        }
        Ok(())
    }

    async fn close(&mut self) -> Result<u64> {
        while !self.sent.is_empty() {
            self.settle_one().await?;
        }
        if let Some(handle) = self.handle.take() {
            self.channel
                .raw
                .close(handle)
                .await
                .map_err(|error| sftp_error(ErrorKind::RemoteFailed, &error).at(&self.uri))?;
        }
        Ok(self.offset)
    }

    async fn abort(&mut self) {
        self.sent.clear();
        if let Some(handle) = self.handle.take() {
            let _ = self.channel.raw.close(handle).await;
        }
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            close_later(&self.channel, handle);
        }
    }
}
