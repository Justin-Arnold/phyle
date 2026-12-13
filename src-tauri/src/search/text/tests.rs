//! Tests of content matching: cancellation while reading and scanning, the
//! size limit, chunk boundaries, and case-insensitive offsets.

use std::fs;
use std::path::Path;

use super::*;
use crate::error::ErrorKind;
use crate::search::fixtures::temp_root;
use crate::search::unified::CONTENT_CAP;

fn cancelled_at(path: &Path) -> Error {
    Error::new(ErrorKind::Cancelled, "Search cancelled.").at(path.to_string_lossy().into_owned())
}

fn literal(query: &str) -> Needle {
    Needle::literal(query, false)
}

#[test]
fn a_capped_read_checks_cancellation_between_chunks() {
    let root = temp_root("cancellable-read");
    let path = root.join("big.bin");
    fs::write(&path, vec![b'x'; READ_BLOCK.saturating_mul(2)]).expect("write read fixture");
    let mut checkpoints = 0_u8;

    let error = read_capped(&path, CONTENT_CAP, &mut || {
        checkpoints = checkpoints.saturating_add(1);
        if checkpoints == 2 {
            Err(cancelled_at(&path))
        } else {
            Ok(())
        }
    })
    .expect_err("second chunk should observe cancellation");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(checkpoints, 2);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn scanning_extracted_text_checks_cancellation_between_lines() {
    let path = Path::new("/tmp/search-cancellable.docx");
    let needle = literal("line");
    let mut checkpoints = 0_u8;

    let error = BestLine::new("search-cancellable.docx", "/tmp", &needle)
        .scan("first line\nsecond line\nthird line", || {
            checkpoints = checkpoints.saturating_add(1);
            if checkpoints == 2 {
                Err(cancelled_at(path))
            } else {
                Ok(())
            }
        })
        .expect_err("second extracted line should observe cancellation");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(checkpoints, 2);
}

#[test]
fn plain_text_search_enforces_the_runtime_byte_limit() {
    let root = temp_root("bounded-plain-text");
    let path = root.join("growing.txt");
    fs::write(&path, b"needle after the configured limit").expect("write bounded fixture");
    let needle = literal("needle");
    let lines = BestLine::new("growing.txt", &root.to_string_lossy(), &needle);

    let line = best_in_file(&path, lines, 8, &mut || Ok(()))
        .expect("bounded plain-text search should not fail");

    assert!(line.is_none());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn plain_text_search_checks_cancellation_between_fixed_size_reads() {
    let root = temp_root("cancellable-plain-text");
    let path = root.join("one-line.txt");
    let bytes = vec![b'x'; READ_BLOCK.saturating_mul(2)];
    fs::write(&path, &bytes).expect("write one-line fixture");
    let needle = literal("needle");
    let lines = BestLine::new("one-line.txt", &root.to_string_lossy(), &needle);
    let mut checkpoints = 0_u8;

    let error = best_in_file(&path, lines, bytes.len() as u64, &mut || {
        checkpoints = checkpoints.saturating_add(1);
        if checkpoints == 4 {
            Err(cancelled_at(&path))
        } else {
            Ok(())
        }
    })
    .expect_err("the first completed chunk should observe cancellation");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(checkpoints, 4);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn plain_text_search_finds_matches_across_read_boundaries() {
    let root = temp_root("boundary-plain-text");
    let path = root.join("boundary.txt");
    let mut bytes = vec![b'a'; READ_BLOCK.saturating_sub(3)];
    bytes.extend_from_slice(b"needle tail");
    fs::write(&path, &bytes).expect("write boundary fixture");
    let needle = literal("needle");
    let lines = BestLine::new("boundary.txt", &root.to_string_lossy(), &needle);

    let line = best_in_file(&path, lines, bytes.len() as u64, &mut || Ok(()))
        .expect("boundary search should complete")
        .expect("boundary-spanning query should match");

    assert_eq!(line.number, 1);
    assert!(line.text.contains("needle"));
    assert_eq!(line.end.saturating_sub(line.start), 6);
    let _ = fs::remove_dir_all(root);
}

#[test]
fn ignoring_case_reports_offsets_into_the_line_as_written() {
    let find = |line: &str, query: &str, case_sensitive: bool| {
        Needle::literal(query, case_sensitive).find(line)
    };

    assert_eq!(find("ÉCOLE normale", "école", false), Some((0, 6)));
    assert_eq!(find("ÉCOLE normale", "école", true), None);
    assert_eq!(find("Ünïcödé", "ÜNÏCÖDÉ", false), Some((0, 11)));
    assert_eq!(find("Straße", "STRASSE", false), None);
    assert_eq!(find("STRASSE", "straße", false), None);
    assert_eq!(find("İstanbul needle", "needle", true), Some((10, 16)));
    assert_eq!(
        find("İstanbul needle", "needle", false),
        Some((10, 16)),
        "İ lowercases to three bytes, but the offsets are the line's"
    );
    assert_eq!(
        find("\u{212A}elvin needle", "needle", false),
        Some((9, 15)),
        "the Kelvin sign lowercases to one byte, but the offsets are the line's"
    );
    let kelvin = "\u{212A}elvin needle";
    assert_eq!(find(kelvin, "kelvin", false), Some((0, 8)));
    assert_eq!(&kelvin[0..8], "\u{212A}elvin");
    // Matching part of İ's lowercase takes the whole character.
    assert_eq!(find("aİb", "i", false), Some((1, 3)));
}
