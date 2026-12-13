//! Tests of the archive module, split by concern, and the fixtures they
//! share.

mod browse;
mod copy_out;
mod create;
mod names;
mod progress;
mod remote;
mod staged;
mod unpacking;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use tar::Builder as TarBuilder;
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::{pack, unpack, uri, PackOptions};
use crate::error::Result;

const NESTED_INNER_MTIME: u64 = 1_700_000_000;

fn test_root(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("phyle-archive-test-{}-{name}", std::process::id()))
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// The URI of `archive`'s root.
fn root_uri(archive: &Path) -> String {
    uri::compose(archive, "")
}

/// Packs `sources` into a new archive with no progress and no cancelling.
fn pack_quietly(sources: &[String], destination: &str, options: &PackOptions) -> Result<()> {
    pack(sources, destination, false, options, |_| {}, || false)
}

/// Unpacks `archives` with no progress and no cancelling.
fn unpack_quietly(archives: &[String], destination: &str) -> Result<Vec<String>> {
    unpack(archives, destination, |_| None, |_| {}, || false)
}

fn assert_no_extract_stages(directory: &Path) {
    let stages = fs::read_dir(directory)
        .expect("read test directory")
        .filter_map(std::result::Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".phyle-extract-")
        })
        .map(|entry| entry.path())
        .collect::<Vec<_>>();

    assert!(stages.is_empty(), "temporary stages remain: {stages:?}");
}

fn write_single_file_zip(path: &Path, entry_name: &str, contents: &[u8]) {
    write_zip_entries(path, &[(entry_name, Some(contents))]);
}

fn write_zip_entries(path: &Path, entries: &[(&str, Option<&[u8]>)]) {
    let file = File::create(path).expect("create zip archive");
    let mut archive = ZipWriter::new(file);

    for (name, contents) in entries {
        match contents {
            Some(contents) => {
                archive
                    .start_file(
                        *name,
                        FileOptions::default().compression_method(CompressionMethod::Stored),
                    )
                    .expect("start zip entry");
                archive.write_all(contents).expect("write zip entry");
            }
            None => {
                archive
                    .add_directory(*name, FileOptions::default())
                    .expect("add zip directory");
            }
        }
    }

    archive.finish().expect("finish zip archive");
}

fn tar_header(entry_type: tar::EntryType, size: u64) -> tar::Header {
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(entry_type);
    header.set_mode(0o644);
    header.set_size(size);
    header.set_mtime(0);
    header
}

fn write_single_tar_entry(path: &Path, entry_name: &str, entry_type: tar::EntryType) {
    let file = File::create(path).expect("create tar archive");
    let mut archive = TarBuilder::new(file);
    let mut header = tar_header(entry_type, 0);

    if entry_type.is_hard_link() || entry_type.is_symlink() {
        archive
            .append_link(&mut header, entry_name, "target.txt")
            .expect("append tar link entry");
    } else {
        archive
            .append_data(&mut header, entry_name, io::empty())
            .expect("append tar entry");
    }

    archive.finish().expect("finish tar archive");
}

/// Writes a tar of a 4-byte regular file `file` and a FIFO `fifo`.
fn write_file_and_fifo_tar(path: &Path, file: &str, fifo: &str) {
    let archive_file = File::create(path).expect("create tar archive");
    let mut archive = TarBuilder::new(archive_file);
    archive
        .append_data(
            &mut tar_header(tar::EntryType::file(), 4),
            file,
            &b"good"[..],
        )
        .expect("append regular tar entry");
    archive
        .append_data(
            &mut tar_header(tar::EntryType::fifo(), 0),
            fifo,
            io::empty(),
        )
        .expect("append fifo tar entry");
    archive.finish().expect("finish tar archive");
}

fn set_file_mtime(path: &Path, secs: u64) {
    OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open file for mtime")
        .set_modified(UNIX_EPOCH + Duration::from_secs(secs))
        .expect("set file mtime");
}

fn file_mode(path: &Path) -> u32 {
    fs::metadata(path)
        .expect("read file mode")
        .permissions()
        .mode()
        & 0o7777
}

/// Builds `source/top.txt`, `source/nested/inner.txt` and
/// `source/nested/deeper/leaf.txt` under `root` and returns `source`.
fn write_nested_source(root: &Path) -> PathBuf {
    let source = root.join("source");
    fs::create_dir_all(source.join("nested").join("deeper")).expect("create nested source");
    fs::write(source.join("top.txt"), "top level").expect("write top file");
    let inner = source.join("nested").join("inner.txt");
    fs::write(&inner, "inner contents").expect("write inner file");
    fs::set_permissions(&inner, fs::Permissions::from_mode(0o640)).expect("set inner file mode");
    set_file_mtime(&inner, NESTED_INNER_MTIME);
    fs::write(
        source.join("nested").join("deeper").join("leaf.txt"),
        "leaf",
    )
    .expect("write leaf file");
    source
}

/// Writes `note.txt` (5 bytes) and `folder/nested.txt` (6 bytes) and
/// archives them, in that order, into `bundle.zip`.
fn write_two_file_zip(root: &Path) -> PathBuf {
    fs::create_dir_all(root.join("folder")).expect("create test directories");
    fs::write(root.join("note.txt"), "hello").expect("write note");
    fs::write(root.join("folder").join("nested.txt"), "nested").expect("write nested");
    let archive_path = root.join("bundle.zip");
    pack_quietly(
        &[
            path_string(&root.join("note.txt")),
            path_string(&root.join("folder")),
        ],
        &path_string(&archive_path),
        &PackOptions::default(),
    )
    .expect("create archive");
    archive_path
}
