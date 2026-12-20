//! Bounded output shared by active and completed runs. Track byte offsets
//! independently of what's still retained so pages stay anchored as data arrives.
use std::collections::VecDeque;

const PAGE: usize = 65536;

#[derive(Clone, Copy)]
pub(super) struct Limits {
    pub per_run: usize,
    pub session: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            per_run: 10_000_000,
            session: 50_000_000,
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
}

struct Block {
    order: u64,
    bytes: VecDeque<u8>,
}

#[derive(Default)]
pub(super) struct Output {
    memory: VecDeque<Block>,
    size: usize,
    total: usize,
}

impl Output {
    pub(super) fn append(&mut self, order: u64, bytes: &[u8]) {
        if self
            .memory
            .back()
            .is_none_or(|block| block.bytes.len() + bytes.len() > PAGE)
        {
            self.memory.push_back(Block {
                order,
                bytes: VecDeque::new(),
            });
        }
        self.memory.back_mut().unwrap().bytes.extend(bytes);
        self.size += bytes.len();
        self.total += bytes.len();
    }

    fn evict(&mut self, count: usize) {
        let block = self.memory.front_mut().unwrap();
        let len = count.min(block.bytes.len());
        block.bytes.drain(..len);
        self.size -= len;
        if block.bytes.is_empty() {
            self.memory.pop_front();
        }
    }

    pub(super) fn page(&mut self, until: Option<usize>) -> OutputPage {
        let dropped = self.total - self.size;
        let end = until.unwrap_or(self.total).clamp(dropped, self.total);
        let start = end.saturating_sub(PAGE).max(dropped);
        let mut data = Vec::with_capacity(end - start);
        let mut offset = self.total - self.size;
        for block in &self.memory {
            let from = start.saturating_sub(offset);
            let to = end.saturating_sub(offset).min(block.bytes.len());
            if from < to {
                data.extend(block.bytes.range(from..to).copied());
            }
            offset += block.bytes.len();
        }
        OutputPage {
            text: String::from_utf8_lossy(&data).into_owned(),
            start,
            end,
            total: self.total,
            dropped,
        }
    }
}

pub(super) fn trim(mut outputs: Vec<&mut Output>, limits: Limits) {
    let mut total = 0;
    for output in &mut outputs {
        while output.size > limits.per_run {
            output.evict(output.size - limits.per_run);
        }
        total += output.size;
    }
    while total > limits.session {
        let Some(output) = outputs
            .iter_mut()
            .filter(|o| o.size > 0)
            .min_by_key(|o| o.memory[0].order)
        else {
            break;
        };
        let before = output.size;
        output.evict(total - limits.session);
        total -= before - output.size;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
