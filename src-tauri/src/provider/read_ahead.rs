//! Reading a remote file ahead while reads follow on from each other, for
//! protocols that read one piece at an offset per request (SFTP and SMB):
//! the next pieces are already asked for while one is handed out, so a copy
//! or a video isn't paced by the round trip. A read anywhere else starts
//! again from there.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

use super::ReadFile;
use crate::error::{Error, ErrorKind, Result};

/// One open file, read a piece at a time.
#[async_trait]
pub trait Pieces: Send + Sync + 'static {
    /// How many bytes one read asks for.
    fn piece_len(&self) -> u32;

    /// Up to `len` bytes at `offset`: fewer only at the file's end, and none
    /// past it.
    async fn read_at(&self, offset: u64, len: u32) -> Result<Bytes>;
}

/// A piece asked for.
struct Asked {
    offset: u64,
    len: u32,
    reply: JoinHandle<Result<Bytes>>,
}

struct State {
    /// Where the next byte handed out starts.
    position: u64,
    /// Bytes already read from `position` on.
    held: Bytes,
    /// Pieces in flight, in order, starting at `position + held.len()`.
    asked: VecDeque<Asked>,
    /// How many pieces to keep in flight beyond what's asked for: none for
    /// a first read, doubling while reads follow on, up to the most.
    ahead: usize,
    /// The file ended at this offset.
    end: Option<u64>,
}

impl State {
    fn reset(&mut self, position: u64) {
        self.stop();
        self.position = position;
        self.held = Bytes::new();
        self.ahead = 0;
        self.end = None;
    }

    /// Stops the pieces in flight.
    fn stop(&mut self) {
        for asked in self.asked.drain(..) {
            asked.reply.abort();
        }
    }

    /// Where the next piece to ask for starts.
    fn next_offset(&self) -> u64 {
        match self.asked.back() {
            Some(asked) => asked.offset + u64::from(asked.len),
            None => self.position + self.held.len() as u64,
        }
    }
}

/// A file open for reading, read ahead with up to `most` pieces in flight.
pub struct ReadAhead<P: Pieces> {
    pieces: Arc<P>,
    uri: String,
    most: usize,
    state: Mutex<State>,
}

impl<P: Pieces> ReadAhead<P> {
    pub fn new(pieces: P, uri: String, most: usize) -> Self {
        Self {
            pieces: Arc::new(pieces),
            uri,
            most: most.max(1),
            state: Mutex::new(State {
                position: 0,
                held: Bytes::new(),
                asked: VecDeque::new(),
                ahead: 0,
                end: None,
            }),
        }
    }

    /// Asks for pieces until `count` are in flight or the file's end is
    /// passed.
    fn ask(&self, state: &mut State, count: usize) {
        while state.asked.len() < count {
            let offset = state.next_offset();
            if state.end.is_some_and(|end| offset >= end) {
                break;
            }
            let len = self.pieces.piece_len();
            let pieces = self.pieces.clone();
            let reply = tokio::spawn(async move { pieces.read_at(offset, len).await });
            state.asked.push_back(Asked { offset, len, reply });
        }
    }
}

#[async_trait]
impl<P: Pieces> ReadFile for ReadAhead<P> {
    async fn read(&self, range: Range<u64>) -> Result<Bytes> {
        let mut state = self.state.lock().await;
        if range.start == state.position {
            state.ahead = (state.ahead * 2).clamp(1, self.most);
        } else {
            state.reset(range.start);
        }
        let wanted = range.end.saturating_sub(range.start) as usize;
        let mut out = BytesMut::with_capacity(wanted);
        let piece = self.pieces.piece_len() as usize;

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

            // Enough pieces for the rest of this read, and the read-ahead.
            let rest = (wanted - out.len()).div_ceil(piece);
            let count = (rest + state.ahead).clamp(1, self.most);
            self.ask(&mut state, count);
            let Some(asked) = state.asked.pop_front() else {
                break;
            };
            let (offset, len) = (asked.offset, asked.len);
            let data = match asked.reply.await {
                Ok(Ok(data)) => data,
                Ok(Err(error)) => {
                    let position = state.position;
                    state.reset(position);
                    return Err(error);
                }
                Err(error) => {
                    let position = state.position;
                    state.reset(position);
                    return Err(Error::new(
                        ErrorKind::RemoteFailed,
                        format!("The read stopped: {error}"),
                    )
                    .at(&self.uri));
                }
            };
            if data.is_empty() {
                // The end of the file: what's in flight past it is empty too.
                state.stop();
                state.end = Some(offset);
                break;
            }
            let got = data.len() as u64;
            state.held = data;
            if got < u64::from(len) {
                // A short piece: the ones after it start in the wrong place.
                state.stop();
            }
        }

        let ahead = state.ahead;
        if ahead > 0 {
            self.ask(&mut state, ahead);
        }
        Ok(out.freeze())
    }
}

impl<P: Pieces> Drop for ReadAhead<P> {
    fn drop(&mut self) {
        if let Ok(mut state) = self.state.try_lock() {
            state.stop();
        }
    }
}
