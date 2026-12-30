//! Bounded output shared by active and completed runs. Track byte offsets
//! independently of what's still retained so pages stay anchored as data arrives.
use super::archive::Archive;
use std::collections::VecDeque;

const PAGE: usize = 65536;

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub per_run: usize,
    pub session: usize,
    pub disk: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            per_run: 10_000_000,
            session: 50_000_000,
            disk: 0,
        }
    }
}

#[derive(serde::Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OutputPage {
    pub text: String,
    pub start: usize,
    pub end: usize,
    pub total: usize,
    pub dropped: usize,
    pub storage_failed: bool,
}

struct Block {
    order: u64,
    bytes: VecDeque<u8>,
}

#[derive(Default)]
pub(super) struct Output {
    memory: VecDeque<Block>,
    archive: Archive,
    last: Option<u64>,
    size: usize,
    total: usize,
}

impl Output {
    pub(super) fn append(&mut self, order: u64, bytes: &[u8]) {
        if self.memory.back().is_none_or(|block| {
            block.bytes.len() + bytes.len() > PAGE || self.last != order.checked_sub(1)
        }) {
            self.memory.push_back(Block {
                order,
                bytes: VecDeque::new(),
            });
        }
        self.memory.back_mut().unwrap().bytes.extend(bytes);
        self.last = Some(order);
        self.size += bytes.len();
        self.total += bytes.len();
    }

    fn evict(&mut self, count: usize, disk: usize) {
        let block = self.memory.front_mut().unwrap();
        let len = count.min(block.bytes.len());
        if disk > 0 {
            let bytes = &block.bytes.make_contiguous()[len.saturating_sub(disk)..len];
            self.archive.write(block.order, bytes, disk);
        }
        block.bytes.drain(..len);
        self.size -= len;
        if block.bytes.is_empty() {
            self.memory.pop_front();
        }
    }

    pub(super) fn page(&mut self, until: Option<usize>) -> OutputPage {
        let dropped = self.total - self.size - self.archive.size;
        let end = until.unwrap_or(self.total).clamp(dropped, self.total);
        let mut start = end.saturating_sub(PAGE).max(dropped);
        let mut data = Vec::with_capacity(end - start);
        let mut offset = self.total - self.size;
        if start < offset {
            data.resize(end.min(offset) - start, 0);
            if self.archive.read(start - dropped, &mut data).is_err() {
                self.archive.disable();
                return self.page(None);
            }
        }
        for block in &self.memory {
            let from = start.saturating_sub(offset);
            let to = end.saturating_sub(offset).min(block.bytes.len());
            if from < to {
                data.extend(block.bytes.range(from..to).copied());
            }
            offset += block.bytes.len();
        }
        // A backwards page may start inside a codepoint. Leave its
        // continuation bytes for the previous page, including across spill.
        if start > dropped {
            let skip = data
                .iter()
                .take(3)
                .take_while(|b| **b & 0xc0 == 0x80)
                .count();
            data.drain(..skip);
            start += skip;
        }
        OutputPage {
            text: String::from_utf8_lossy(&data).into_owned(),
            start,
            end,
            total: self.total,
            dropped,
            storage_failed: self.archive.failed,
        }
    }
}

pub(super) fn trim(mut outputs: Vec<&mut Output>, limits: Limits) {
    // Evict a block at a time. Reserve space before writing so even
    // lowering a limit while commands run cannot overfill temporary storage.
    let mut stored: usize = outputs.iter().map(|o| o.archive.size).sum();
    let mut total: usize = outputs.iter().map(|o| o.size).sum();
    loop {
        // Apply per-command limits first. A burst above one command’s
        // allowance must not evict other runs while their data still fits.
        let over = if outputs.iter().any(|o| o.size > limits.per_run) {
            0
        } else {
            total.saturating_sub(limits.session)
        };
        let next = outputs
            .iter()
            .enumerate()
            .filter(|(_, o)| o.size > limits.per_run || (over > 0 && o.size > 0))
            .min_by_key(|(_, o)| o.memory[0].order)
            .map(|(i, o)| {
                (
                    i,
                    over.max(o.size.saturating_sub(limits.per_run))
                        .min(o.memory[0].bytes.len()),
                )
            });
        let reserve = next.map_or(0, |(_, len)| len.min(limits.disk));
        while stored + reserve > limits.disk {
            let Some((i, _)) = outputs
                .iter()
                .enumerate()
                .filter_map(|(i, o)| o.archive.oldest().map(|order| (i, order)))
                .min_by_key(|(_, order)| *order)
            else {
                break;
            };
            stored -= outputs[i].archive.discard();
        }
        let Some((index, len)) = next else {
            break;
        };
        let output = &mut outputs[index];
        stored -= output.archive.size;
        output.evict(len, limits.disk);
        stored += output.archive.size;
        total -= len;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_boundaries_preserve_unicode() {
        let mut output = Output::default();
        let text = format!("one🦀{}", "x".repeat(PAGE - 2));
        output.append(1, text.as_bytes());
        let last = output.page(None);
        let first = output.page(Some(last.start));
        assert_eq!(first.text + &last.text, text);
    }

    #[test]
    fn spill_is_globally_bounded_and_disabling_it_drops_old_text() {
        let mut a = Output::default();
        let mut b = Output::default();
        let limits = Limits {
            per_run: 3,
            session: 6,
            disk: 5,
        };
        a.append(1, b"12345678");
        trim(vec![&mut a, &mut b], limits);
        assert_eq!(a.page(Some(6)).text, "123456");
        b.append(2, b"abcdefgh");
        trim(vec![&mut a, &mut b], limits);
        assert_eq!(a.page(None).text, "678");
        assert_eq!(b.page(None).text, "abcdefgh");
        assert!(a.archive.size + b.archive.size <= limits.disk);
        trim(vec![&mut a, &mut b], Limits { disk: 0, ..limits });
        assert_eq!(b.page(None).text, "fgh");
        assert_eq!(b.archive.size, 0);
    }

    #[test]
    fn unavailable_storage_keeps_the_memory_tail_and_reports_it() {
        let mut output = Output::default();
        output.archive.disable();
        output.append(1, b"abcde");
        trim(
            vec![&mut output],
            Limits {
                per_run: 3,
                session: 6,
                disk: 5,
            },
        );
        let page = output.page(None);
        assert_eq!(page.text, "cde");
        assert!(page.storage_failed);
    }

    #[test]
    fn retains_the_newest_bytes_across_runs_and_pages_long_lines() {
        let (mut a, mut b) = (Output::default(), Output::default());
        a.append(1, b"12345678");
        b.append(2, b"abcd");
        trim(
            vec![&mut a, &mut b],
            Limits {
                per_run: 5,
                session: 7,
                disk: 0,
            },
        );
        assert_eq!(a.page(None).text, "678");
        assert_eq!(a.page(None).dropped, 5);
        assert_eq!(b.page(None).text, "abcd");
        b.append(3, &[b'z'; PAGE]);
        assert_eq!(b.page(None).start, 4);
        assert_eq!(b.page(Some(4)).text, "abcd");
    }
}
