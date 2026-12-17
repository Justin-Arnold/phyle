//! Copying one file: by reflink when the filesystem can share its blocks,
//! else `copy_file_range`, else a buffered loop; then its permissions and
//! times.

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::io::AsRawFd;
use std::path::Path;

use super::stage::StagedReplace;
use super::walk::Walk;
use crate::error::{Error, Result};
use crate::model::Progress;

/// The most `copy_file_range` moves per call, so a pause, a cancel and
/// progress stay prompt on a huge file.
const RANGE_CHUNK: usize = 16 * 1024 * 1024;
const BUFFER_LEN: usize = 256 * 1024;

impl<F, C> Walk<F, C>
where
    F: FnMut(Progress),
    C: FnMut(Option<&Path>) -> Result<()>,
{
    /// Copies file `from` to `to`. With `overwrite`, the copy is written to a
    /// stage beside `to`, flushed, and put over `to` by a rename only once
    /// complete, so a failure or a cancel leaves `to` as it was.
    pub(super) fn write_file(
        &mut self,
        from: &Path,
        to: &Path,
        metadata: &fs::Metadata,
        overwrite: bool,
    ) -> Result<()> {
        self.write_file_with(from, to, metadata, overwrite, |walk, reader, writer| {
            walk.copy_bytes(reader, writer, from, to, metadata.len())
        })
    }

    /// [`Walk::write_file`], with `contents` writing the file's bytes.
    pub(super) fn write_file_with<W>(
        &mut self,
        from: &Path,
        to: &Path,
        metadata: &fs::Metadata,
        overwrite: bool,
        contents: W,
    ) -> Result<()>
    where
        W: FnOnce(&mut Self, &File, &mut File) -> Result<()>,
    {
        let stage = overwrite.then(|| StagedReplace::new(to)).transpose()?;
        let write_to = stage.as_ref().map_or(to, StagedReplace::path);
        let reader = File::open(from)
            .map_err(|error| Error::io("Unable to open source file", from, error))?;
        let mut writer = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(write_to)
            .map_err(|error| Error::io("Unable to create destination file", to, error))?;

        self.tally.file_started(metadata.len());
        self.emit(Some(from), true);

        contents(self, &reader, &mut writer)?;

        // Best effort: some filesystems (FAT, some network shares) can't keep
        // permissions or times, and that mustn't fail the copy.
        carry_metadata(&writer, metadata);

        if stage.is_some() {
            writer
                .sync_all()
                .map_err(|error| Error::io("Unable to flush replacement file", to, error))?;
        }

        drop(writer);

        if let Some(stage) = stage {
            self.check(from)?;
            stage.finish(to)?;
        }

        self.tally.file_done();
        self.emit(Some(from), true);
        Ok(())
    }

    /// Writes the bytes of `reader` to `writer` the fastest way the files
    /// allow.
    fn copy_bytes(
        &mut self,
        reader: &File,
        writer: &mut File,
        from: &Path,
        to: &Path,
        len: u64,
    ) -> Result<()> {
        // A reflink finishes in one call. Check before it so parallel
        // workers can pause or cancel between files even on a cloned tree.
        self.check(from)?;
        if reflink(reader, writer) {
            self.tally.advance(len);
            self.emit(Some(from), true);
            return Ok(());
        }

        if self.copy_range(reader, writer, from)? {
            return Ok(());
        }

        self.copy_through_buffer(reader, writer, from, to)
    }

    /// Copies in the kernel with `copy_file_range`, which also keeps sparse
    /// regions, until the end of the source. False when the call isn't
    /// supported for these two files, with both offsets unmoved so a
    /// buffered copy can take over.
    fn copy_range(&mut self, reader: &File, writer: &File, from: &Path) -> Result<bool> {
        let mut first = true;

        loop {
            // SAFETY: both descriptors are open for the call; null offsets
            // advance the files' own positions.
            let copied = unsafe {
                libc::copy_file_range(
                    reader.as_raw_fd(),
                    std::ptr::null_mut(),
                    writer.as_raw_fd(),
                    std::ptr::null_mut(),
                    RANGE_CHUNK,
                    0,
                )
            };

            if copied < 0 {
                let error = std::io::Error::last_os_error();
                let unsupported = matches!(
                    error.raw_os_error(),
                    Some(
                        libc::ENOSYS | libc::EXDEV | libc::EOPNOTSUPP | libc::EINVAL | libc::EBADF
                    )
                );

                if first && unsupported {
                    return Ok(false);
                }

                return Err(Error::io("Unable to copy file", from, error));
            }

            if copied == 0 {
                return Ok(true);
            }

            self.tally.advance(copied as u64);
            self.emit(Some(from), false);
            first = false;
            self.check(from)?;
        }
    }

    /// Copies through a buffer, from wherever the source's position is.
    fn copy_through_buffer(
        &mut self,
        mut reader: &File,
        writer: &mut File,
        from: &Path,
        to: &Path,
    ) -> Result<()> {
        let mut buffer = vec![0_u8; BUFFER_LEN];

        loop {
            self.check(from)?;

            let read = reader
                .read(&mut buffer)
                .map_err(|error| Error::io("Unable to read source file", from, error))?;

            if read == 0 {
                return Ok(());
            }

            writer
                .write_all(&buffer[..read])
                .map_err(|error| Error::io("Unable to write destination file", to, error))?;
            self.tally.advance(read as u64);
            self.emit(Some(from), false);
        }
    }
}

/// Shares the source's blocks with the destination (Btrfs, XFS, bcachefs and
/// others): an instant copy-on-write copy.
fn reflink(reader: &File, writer: &File) -> bool {
    // FICLONE = _IOW(0x94, 9, int), the same on every Linux architecture.
    const FICLONE: libc::c_ulong = 0x4004_9409;

    // SAFETY: both descriptors are open for the call.
    unsafe { libc::ioctl(writer.as_raw_fd(), FICLONE, reader.as_raw_fd()) == 0 }
}

/// Gives an open file or folder the source's permissions and modified and
/// accessed times, ignoring what the filesystem refuses.
pub(super) fn carry_metadata(file: &File, source: &fs::Metadata) {
    let _ = file.set_permissions(source.permissions());

    if let Ok(modified) = source.modified() {
        let mut times = fs::FileTimes::new().set_modified(modified);

        if let Ok(accessed) = source.accessed() {
            times = times.set_accessed(accessed);
        }

        let _ = file.set_times(times);
    }
}
