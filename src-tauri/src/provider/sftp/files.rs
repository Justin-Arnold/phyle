//! Open handles on the server: a folder being listed, a file being read
//! ahead, and a file being written with its writes in flight together.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::rawsession::PendingWrite;
use russh_sftp::protocol::{SftpHandle, StatusCode};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use super::connect::Channel;
use super::sftp_error;
use crate::error::{ErrorKind, Result};
use crate::provider::{ReadFile, WriteFile};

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

/// A read sent to the server.
struct Asked {
    offset: u64,
    len: u32,
    reply: JoinHandle<std::result::Result<Vec<u8>, SftpError>>,
}

impl Asked {
    /// The bytes it got; empty at the end of the file.
    async fn bytes(self) -> std::result::Result<Vec<u8>, SftpError> {
        match self.reply.await {
            Ok(Ok(data)) => Ok(data),
            Ok(Err(SftpError::Status(status))) if status.status_code == StatusCode::Eof => {
                Ok(Vec::new())
            }
            Ok(Err(error)) => Err(error),
            Err(error) => Err(SftpError::IO(error.to_string())),
        }
    }
}

struct ReadState {
    /// Where the next byte handed out starts.
    position: u64,
    /// Bytes already read from `position` on.
    held: Bytes,
    /// Reads in flight, in order, starting at `position + held.len()`.
    asked: VecDeque<Asked>,
    /// How many reads to keep in flight beyond what's asked for: none for a
    /// first read, doubling while reads follow on, up to [`MOST_IN_FLIGHT`].
    ahead: usize,
    /// The file ended at this offset.
    end: Option<u64>,
}

impl ReadState {
    fn reset(&mut self, position: u64) {
        for asked in self.asked.drain(..) {
            asked.reply.abort();
        }
        self.position = position;
        self.held = Bytes::new();
        self.ahead = 0;
        self.end = None;
    }

    /// Where the next read to send starts.
    fn next_offset(&self) -> u64 {
        match self.asked.back() {
            Some(asked) => asked.offset + u64::from(asked.len),
            None => self.position + self.held.len() as u64,
        }
    }
}

/// A file open for reading, read ahead while reads follow on from each
/// other. A read anywhere else starts again from there.
pub struct Reader {
    channel: Arc<Channel>,
    handle: SftpHandle,
    uri: String,
    state: Mutex<ReadState>,
}

impl Reader {
    pub fn new(channel: Arc<Channel>, handle: SftpHandle, uri: String) -> Self {
        Self {
            channel,
            handle,
            uri,
            state: Mutex::new(ReadState {
                position: 0,
                held: Bytes::new(),
                asked: VecDeque::new(),
                ahead: 0,
                end: None,
            }),
        }
    }

    /// Sends reads until `count` are in flight or the file's end is passed.
    fn ask(&self, state: &mut ReadState, count: usize) {
        while state.asked.len() < count {
            let offset = state.next_offset();
            if state.end.is_some_and(|end| offset >= end) {
                break;
            }
            let len = self.channel.read_len;
            let channel = self.channel.clone();
            let handle = self.handle.clone();
            let reply = tokio::spawn(async move {
                channel
                    .raw
                    .read(handle, offset, len)
                    .await
                    .map(|data| data.data)
            });
            state.asked.push_back(Asked { offset, len, reply });
        }
    }
}

#[async_trait]
impl ReadFile for Reader {
    async fn read(&self, range: Range<u64>) -> Result<Bytes> {
        let mut state = self.state.lock().await;
        if range.start == state.position {
            state.ahead = (state.ahead * 2).clamp(1, MOST_IN_FLIGHT);
        } else {
            state.reset(range.start);
        }
        let wanted = range.end.saturating_sub(range.start) as usize;
        let mut out = BytesMut::with_capacity(wanted);

        while out.len() < wanted {
            if !state.held.is_empty() {
                let take = state.held.len().min(wanted - out.len());
                out.extend_from_slice(&state.held.split_to(take));
                state.position += take as u64;
                continue;
            }
            if state.end.is_some_and(|end| state.position >= end) {
                break;
            }

            // Enough reads for the rest of this one, and the read-ahead.
            let rest = (wanted - out.len()).div_ceil(self.channel.read_len as usize);
            let count = (rest + state.ahead).clamp(1, MOST_IN_FLIGHT);
            self.ask(&mut state, count);
            let Some(asked) = state.asked.pop_front() else {
                break;
            };
            let (offset, len) = (asked.offset, asked.len);
            let data = match asked.bytes().await {
                Ok(data) => data,
                Err(error) => {
                    let position = state.position;
                    state.reset(position);
                    return Err(sftp_error(ErrorKind::RemoteFailed, &error).at(&self.uri));
                }
            };
            if data.is_empty() {
                // The end of the file: what's in flight past it is empty too.
                for asked in state.asked.drain(..) {
                    asked.reply.abort();
                }
                state.end = Some(offset);
                break;
            }
            let got = data.len() as u64;
            state.held = Bytes::from(data);
            if got < u64::from(len) {
                // A short read: the reads after it start in the wrong place.
                for asked in state.asked.drain(..) {
                    asked.reply.abort();
                }
            }
        }

        let ahead = state.ahead;
        if ahead > 0 {
            self.ask(&mut state, ahead);
        }
        Ok(out.freeze())
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.try_lock() {
            for asked in state.asked.drain(..) {
                asked.reply.abort();
            }
        }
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
