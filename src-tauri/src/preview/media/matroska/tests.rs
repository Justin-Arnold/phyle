//! Tests of finding and hiding a Matroska file's subtitle tracks, and the
//! made-up film the HTTP tests send.

use std::io::Write;
use std::path::Path;

use super::{is_matroska, subtitle_types, Hiding};

const EBML: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];
const SEGMENT: [u8; 4] = [0x18, 0x53, 0x80, 0x67];
const SEEK_HEAD: [u8; 4] = [0x11, 0x4D, 0x9B, 0x74];
const INFO: [u8; 4] = [0x15, 0x49, 0xA9, 0x66];
const TRACKS: [u8; 4] = [0x16, 0x54, 0xAE, 0x6B];
const CLUSTER: [u8; 4] = [0x1F, 0x43, 0xB6, 0x75];

/// An element whose size takes eight bytes.
fn wide(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0x01);
    out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
    out.extend_from_slice(body);
    out
}

/// An element whose size takes one byte.
fn small(id: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.push(0x80 | u8::try_from(body.len()).expect("a small body"));
    out.extend_from_slice(body);
    out
}

/// A TrackEntry with its number and its type's bytes.
fn track(number: u8, kind: &[u8]) -> Vec<u8> {
    let mut body = small(&[0xD7], &[number]);
    body.extend(small(&[0x83], kind));
    body.extend(small(&[0x86], b"S_TEXT/UTF8"));
    small(&[0xAE], &body)
}

/// A film: video, audio, a subtitle track numbered 17 (0x11, a subtitle's
/// type) and a subtitle track whose type takes two bytes, then a cluster of
/// 0x11 bytes. The Segment's size is unknown, or known when `sized`.
fn made_up(sized: bool, tracks_after_cluster: bool) -> Vec<u8> {
    let tracks = wide(
        &TRACKS,
        &[
            track(1, &[0x01]),
            track(2, &[0x02]),
            track(0x11, &[0x11]),
            track(4, &[0x00, 0x11]),
        ]
        .concat(),
    );
    let cluster = wide(&CLUSTER, &[0x11; 200]);
    let mut segment = wide(&SEEK_HEAD, &[0; 40]);
    segment.extend(wide(&INFO, &[0; 20]));
    if tracks_after_cluster {
        segment.extend(cluster);
        segment.extend(tracks);
    } else {
        segment.extend(tracks);
        segment.extend(cluster);
    }

    let mut file = wide(&EBML, &small(&[0x42, 0x82], b"matroska"));
    if sized {
        file.extend(wide(&SEGMENT, &segment));
    } else {
        file.extend(SEGMENT);
        file.extend([0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
        file.extend(segment);
    }
    file
}

/// A made-up film, and where its two subtitle tracks' types are.
pub(in crate::preview::media) fn film() -> (Vec<u8>, Vec<u64>) {
    let file = made_up(false, false);
    let types = expected(&file);
    (file, types)
}

/// Where the subtitle types are in a made-up film, found by their bytes.
fn expected(file: &[u8]) -> Vec<u64> {
    let one = file
        .windows(3)
        .position(|bytes| bytes == [0x83, 0x81, 0x11])
        .expect("a one-byte subtitle type")
        + 2;
    let two = file
        .windows(4)
        .position(|bytes| bytes == [0x83, 0x82, 0x00, 0x11])
        .expect("a two-byte subtitle type")
        + 3;
    vec![one as u64, two as u64]
}

#[test]
fn finds_each_subtitle_track_s_type_and_nothing_else() {
    for sized in [false, true] {
        let file = made_up(sized, false);
        let types = subtitle_types(&file);
        assert_eq!(types, expected(&file), "sized: {sized}");
        // The track numbered 17 has 0x11 in its number, which stays.
        let number = file
            .windows(3)
            .position(|bytes| bytes == [0xD7, 0x81, 0x11])
            .expect("track 17's number")
            + 2;
        assert!(!types.contains(&(number as u64)));
    }
}

#[test]
fn finds_nothing_in_other_files() {
    assert!(subtitle_types(b"").is_empty());
    assert!(subtitle_types(b"\x00\x00\x00\x18ftypmp42\x00\x00\x00\x00mp42isom").is_empty());
    assert!(subtitle_types(&[0x11; 4096]).is_empty());
    assert!(subtitle_types(&[0xFF; 64]).is_empty());
}

#[test]
fn finds_nothing_when_the_tracks_are_cut_off_or_after_a_cluster() {
    let file = made_up(false, false);
    let (_, types) = film();
    let cut = usize::try_from(types[0]).expect("a small offset");
    assert!(subtitle_types(&file[..cut]).is_empty());
    assert!(subtitle_types(&made_up(false, true)).is_empty());
}

#[test]
fn knows_matroska_files_by_their_extension() {
    for name in [
        "film.mkv",
        "Film.MKV",
        "song.mka",
        "film.mk3d",
        "clip.webm",
        "song.weba",
    ] {
        assert!(is_matroska(Path::new(name)), "{name}");
    }
    for name in ["film.mp4", "film", "mkv", "film.mkv.part"] {
        assert!(!is_matroska(Path::new(name)), "{name}");
    }
}

#[test]
fn hiding_changes_only_the_types_whatever_the_pieces() {
    let original: Vec<u8> = (0..32).collect();
    let types = [3, 10, 31];
    for split in 0..original.len() {
        // The bytes from 2 on, written in two pieces.
        let mut out = Vec::new();
        let mut hiding = Hiding::new(&mut out, 2, &types);
        hiding
            .write_all(&original[2..2 + split.min(30)])
            .expect("write");
        hiding
            .write_all(&original[2 + split.min(30)..])
            .expect("write");

        let mut want = original[2..].to_vec();
        for at in types {
            want[usize::try_from(at - 2).expect("a small offset")] = 0x12;
        }
        assert_eq!(out, want, "split at {split}");
    }
}
