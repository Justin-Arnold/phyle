//! Leaving out the subtitle tracks of a Matroska file (MKV, WebM) in the bytes
//! the media server sends. WebKit's player won't show a film's first frame
//! until each subtitle track has sent it something. A film's first subtitle
//! usually comes after more picture than GStreamer's queues hold, so the
//! demuxer never gets to it and the film never starts. A track whose type
//! says it's menu buttons is one the demuxer skips. The file isn't changed.

use std::io::{self, Write};
use std::path::Path;

/// How much of the start of a file is read to find its tracks.
pub(super) const HEAD: u64 = 1 << 20;

const EBML: u32 = 0x1A45_DFA3;
const SEGMENT: u32 = 0x1853_8067;
const TRACKS: u32 = 0x1654_AE6B;
const TRACK_ENTRY: u32 = 0xAE;
const TRACK_TYPE: u32 = 0x83;
const CLUSTER: u32 = 0x1F43_B675;

const SUBTITLE: u8 = 0x11;
/// The track type for menu buttons.
const BUTTONS: u8 = 0x12;

/// Whether `name` is a Matroska file, by its extension.
pub(super) fn is_matroska(name: &Path) -> bool {
    name.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            ["mkv", "mka", "mk3d", "webm", "weba"]
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

/// Where in the file each subtitle track's type is, from the file's first
/// bytes, `head`. Nothing for a file that isn't Matroska, or whose tracks
/// don't end within `head`.
pub(super) fn subtitle_types(head: &[u8]) -> Vec<u64> {
    let Some(tracks) = tracks(head) else {
        return Vec::new();
    };
    let mut types = Vec::new();
    for entry in children(head, tracks).filter(|child| child.id == TRACK_ENTRY) {
        for field in children(head, entry.data.clone()) {
            let value = &head[field.data.clone()];
            let is_subtitle = field.id == TRACK_TYPE
                && value.split_last().is_some_and(|(last, rest)| {
                    *last == SUBTITLE && rest.iter().all(|byte| *byte == 0)
                });
            if is_subtitle {
                types.push(field.data.end as u64 - 1);
            }
        }
    }
    types
}

/// The Tracks element's contents, when the file starts with an EBML header
/// and a Segment, and its Tracks come before the first Cluster and end
/// within `head`.
fn tracks(head: &[u8]) -> Option<std::ops::Range<usize>> {
    let ebml = element(head, 0).filter(|ebml| ebml.id == EBML)?;
    // The Segment runs to the end of the file, so only its header is read.
    let (id, mut at, _) = header(head, ebml.data.end)?;
    if id != SEGMENT {
        return None;
    }
    loop {
        let (id, start, size) = header(head, at)?;
        match id {
            TRACKS => return element(head, at).map(|tracks| tracks.data),
            CLUSTER => return None,
            _ => at = start.checked_add(usize::try_from(size?).ok()?)?,
        }
    }
}

/// An element: its id, and where its contents are in the bytes it was read
/// from.
struct Element {
    id: u32,
    data: std::ops::Range<usize>,
}

/// The element at `at` in `bytes`, if its header and contents are all
/// there. An element of unknown size isn't read.
fn element(bytes: &[u8], at: usize) -> Option<Element> {
    let (id, start, size) = header(bytes, at)?;
    let end = start.checked_add(usize::try_from(size?).ok()?)?;
    (end <= bytes.len()).then_some(Element {
        id,
        data: start..end,
    })
}

/// The id of the element at `at` in `bytes`, where its contents start, and
/// their size, unless it's unknown.
fn header(bytes: &[u8], at: usize) -> Option<(u32, usize, Option<u64>)> {
    let (id, id_len) = vint(bytes, at, 4)?;
    let (size, size_len) = vint(bytes, at + id_len, 8)?;
    // The id keeps its length marker. The size doesn't, and all ones means
    // it's unknown.
    let marker = 1_u64 << (7 * size_len);
    let size = size & (marker - 1);
    let size = (size != marker - 1).then_some(size);
    Some((u32::try_from(id).ok()?, at + id_len + size_len, size))
}

/// The elements in `range` of `bytes`, up to the first that can't be read.
fn children(bytes: &[u8], range: std::ops::Range<usize>) -> impl Iterator<Item = Element> + '_ {
    let mut at = range.start;
    std::iter::from_fn(move || {
        let child = element(&bytes[..range.end], at)?;
        at = child.data.end;
        Some(child)
    })
}

/// The variable-length number at `at`, at most `longest` bytes, with its
/// length marker, and how many bytes it takes.
fn vint(bytes: &[u8], at: usize, longest: usize) -> Option<(u64, usize)> {
    let first = *bytes.get(at)?;
    let len = first.leading_zeros() as usize + 1;
    if len > longest {
        return None;
    }
    let value = bytes
        .get(at..at + len)?
        .iter()
        .fold(0_u64, |value, byte| value << 8 | u64::from(*byte));
    Some((value, len))
}

/// Writes a file's bytes from `at` on to `out`, with the subtitle track types
/// at `types` changed to menu buttons.
pub(super) struct Hiding<'a, W> {
    out: W,
    at: u64,
    types: &'a [u64],
}

impl<'a, W: Write> Hiding<'a, W> {
    pub(super) fn new(out: W, at: u64, types: &'a [u64]) -> Self {
        Self { out, at, types }
    }
}

impl<W: Write> Write for Hiding<'_, W> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let end = self.at + bytes.len() as u64;
        let mut inside = self
            .types
            .iter()
            .filter(|at| (self.at..end).contains(*at))
            .peekable();
        if inside.peek().is_none() {
            self.out.write_all(bytes)?;
        } else {
            let mut changed = bytes.to_vec();
            for at in inside {
                changed[(at - self.at) as usize] = BUTTONS;
            }
            self.out.write_all(&changed)?;
        }
        self.at = end;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }
}

#[cfg(test)]
pub(super) mod tests;
