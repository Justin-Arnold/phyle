//! Reading a local file for its best matching line: plain text is streamed
//! line by line; documents are read whole, up to the size cap, and their text
//! extracted first. Cancellation is checked between reads and lines.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek};
use std::path::Path;

use crate::error::{Error, Result};
use crate::search::extract::{searchable_text, Format};
use crate::search::looks_binary;

use super::{BestLine, LineHit};

/// How much is read at a time.
pub(crate) const READ_BLOCK: usize = 256 * 1024;

/// The best line of the file at `path`, or `None` when it can't be opened,
/// looks binary, or turns out bigger than `max_bytes`.
pub(crate) fn best_in_file(
    path: &Path,
    lines: BestLine,
    max_bytes: u64,
    checkpoint: &mut impl FnMut() -> Result<()>,
) -> Result<Option<LineHit>> {
    if Format::from_path(path).is_some() {
        best_in_document(path, lines, max_bytes, checkpoint)
    } else {
        best_in_plain_text(path, lines, max_bytes, checkpoint)
    }
}

fn best_in_document(
    path: &Path,
    lines: BestLine,
    max_bytes: u64,
    checkpoint: &mut impl FnMut() -> Result<()>,
) -> Result<Option<LineHit>> {
    let Some(bytes) = read_capped(path, max_bytes, checkpoint)? else {
        return Ok(None);
    };

    checkpoint()?;
    let Some(text) = searchable_text(path, &bytes) else {
        return Ok(None);
    };
    checkpoint()?;

    lines.scan(&text, checkpoint)
}

/// The whole file, read a chunk at a time, or `None` when it can't be read or
/// holds more than `max_bytes`.
pub(crate) fn read_capped(
    path: &Path,
    max_bytes: u64,
    checkpoint: &mut impl FnMut() -> Result<()>,
) -> Result<Option<Vec<u8>>> {
    let Ok(mut file) = File::open(path) else {
        return Ok(None);
    };
    let limit = max_bytes.saturating_add(1);
    let mut bytes = Vec::new();
    let mut chunk = vec![0_u8; READ_BLOCK];

    while (bytes.len() as u64) < limit {
        checkpoint()?;
        let wanted = limit
            .saturating_sub(bytes.len() as u64)
            .min(READ_BLOCK as u64);
        let wanted = usize::try_from(wanted).unwrap_or(READ_BLOCK);
        let Ok(read) = file.read(&mut chunk[..wanted]) else {
            return Ok(None);
        };

        if read == 0 {
            checkpoint()?;
            return Ok(Some(bytes));
        }

        bytes.extend_from_slice(&chunk[..read]);
    }

    checkpoint()?;
    Ok(None)
}

fn best_in_plain_text(
    path: &Path,
    mut lines: BestLine,
    max_bytes: u64,
    checkpoint: &mut impl FnMut() -> Result<()>,
) -> Result<Option<LineHit>> {
    let unreadable = |error: io::Error| Error::io("Unable to read search candidate", path, error);
    let Ok(mut file) = File::open(path) else {
        return Ok(None);
    };
    checkpoint()?;

    let mut probe = [0_u8; 8192];
    let probe_len = usize::try_from(max_bytes.min(probe.len() as u64)).unwrap_or(probe.len());
    let probed = file.read(&mut probe[..probe_len]).map_err(unreadable)?;
    checkpoint()?;

    if looks_binary(&probe[..probed]) {
        return Ok(None);
    }

    file.rewind().map_err(unreadable)?;

    let mut reader = BufReader::with_capacity(READ_BLOCK, file);
    let mut partial = Vec::new();
    let mut number = 0_usize;
    let mut total = 0_u64;

    loop {
        checkpoint()?;
        let chunk = reader.fill_buf().map_err(unreadable)?;

        if chunk.is_empty() {
            break;
        }

        let len = chunk.len();

        if len as u64 > max_bytes.saturating_sub(total) {
            return Ok(None);
        }

        for piece in chunk.split_inclusive(|byte| *byte == b'\n') {
            partial.extend_from_slice(piece);

            if piece.ends_with(b"\n") {
                number = number.saturating_add(1);
                lines.push(number, &String::from_utf8_lossy(&partial));
                partial.clear();
            }
        }

        total = total.saturating_add(len as u64);
        reader.consume(len);
        checkpoint()?;
    }

    if !partial.is_empty() {
        checkpoint()?;
        number = number.saturating_add(1);
        lines.push(number, &String::from_utf8_lossy(&partial));
    }

    Ok(lines.finish())
}
