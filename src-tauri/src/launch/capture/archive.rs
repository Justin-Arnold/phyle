//! Private, unlinked segments. Once a segment is open its file descriptor
//! is the only handle, so even a crash cannot leave readable history behind.
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::unix::fs::{FileExt, OpenOptionsExt};

use crate::opened;

fn temporary() -> io::Result<File> {
    let folder = opened::new_folder(opened::Kind::Workspace, None)
        .map_err(|error| io::Error::other(error.message))?;
    let path = folder.join("output");
    let file = OpenOptions::new()
        .create_new(true)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(&path);
    if file.is_ok() {
        fs::remove_file(&path)?;
    }
    let _ = fs::remove_dir(folder);
    file
}

struct Segment {
    file: File,
    order: u64,
    len: usize,
}

#[derive(Default)]
pub(super) struct Archive {
    segments: VecDeque<Segment>,
    pub size: usize,
    pub failed: bool,
}

impl Archive {
    pub fn disable(&mut self) {
        self.segments.clear();
        self.size = 0;
        self.failed = true;
    }

    pub fn oldest(&self) -> Option<u64> {
        self.segments.front().map(|s| s.order)
    }

    pub fn discard(&mut self) -> usize {
        let size = self.segments.pop_front().unwrap().len;
        self.size -= size;
        size
    }

    pub fn write(&mut self, order: u64, bytes: &[u8], budget: usize) {
        if self.failed || bytes.is_empty() {
            return;
        }
        if self.append(order, bytes, budget).is_err() {
            self.disable();
        }
    }

    fn append(&mut self, order: u64, bytes: &[u8], budget: usize) -> io::Result<()> {
        // Bound the number of open file descriptors, while retaining a
        // useful tail when a small disk allowance fills up.
        let chunk = (budget / 8).clamp(1, 1_000_000);
        if self
            .segments
            .back()
            .is_none_or(|s| s.len + bytes.len() > chunk)
        {
            self.segments.push_back(Segment {
                file: temporary()?,
                order,
                len: 0,
            });
        }
        let segment = self.segments.back_mut().unwrap();
        segment.file.write_all_at(bytes, segment.len as u64)?;
        segment.len += bytes.len();
        self.size += bytes.len();
        Ok(())
    }

    pub fn read(&self, mut offset: usize, mut data: &mut [u8]) -> io::Result<()> {
        for segment in &self.segments {
            if data.is_empty() {
                break;
            }
            if offset < segment.len {
                let n = data.len().min(segment.len - offset);
                segment.file.read_exact_at(&mut data[..n], offset as u64)?;
                data = &mut data[n..];
            }
            offset = offset.saturating_sub(segment.len);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn storage_is_private_and_has_no_name_while_in_use() {
        let mut archive = Archive::default();
        archive.write(1, b"secret", 1000);
        let info = archive.segments[0].file.metadata().unwrap();
        assert_eq!(info.nlink(), 0);
        assert_eq!(info.mode() & 0o077, 0);
        assert_eq!(archive.discard(), 6);
        assert!(archive.segments.is_empty());
    }

    #[test]
    fn a_write_error_disables_spill_and_releases_segments() {
        let mut archive = Archive::default();
        let file = File::open("/dev/null").unwrap();
        archive.segments.push_back(Segment {
            file,
            order: 1,
            len: 0,
        });
        archive.write(2, b"failed", 1000);
        assert!(archive.failed);
        assert!(archive.segments.is_empty());
    }
}
