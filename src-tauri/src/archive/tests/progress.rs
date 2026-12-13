//! The progress reported while archives are created and unpacked, and
//! cancelling creation.

use std::fs;

use super::*;
use crate::archive::PackFormat;
use crate::error::ErrorKind;
use crate::model::Progress;

type ProgressTuple = (u64, u64, u64, u64, Option<String>, u64, u64);

fn progress_tuple(progress: &Progress) -> ProgressTuple {
    (
        progress.processed_bytes,
        progress.total_bytes,
        progress.processed_entries,
        progress.total_entries,
        progress.current_path.clone(),
        progress.current_bytes,
        progress.current_total_bytes,
    )
}

#[test]
fn creating_a_zip_reports_measured_totals_through_progress() {
    let root = test_root("create-progress");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("folder")).expect("create test directories");
    fs::write(root.join("note.txt"), "hello").expect("write note");
    fs::write(root.join("folder").join("nested.txt"), "nested").expect("write nested");
    let archive_path = root.join("bundle.zip");
    let mut events = Vec::new();

    pack(
        &[
            path_string(&root.join("note.txt")),
            path_string(&root.join("folder")),
        ],
        &path_string(&archive_path),
        false,
        &PackOptions::default(),
        |progress| events.push(progress_tuple(&progress)),
        || false,
    )
    .expect("create archive");

    let note = Some(path_string(&root.join("note.txt")));
    let folder = Some(path_string(&root.join("folder")));
    let nested = Some(path_string(&root.join("folder").join("nested.txt")));
    assert_eq!(
        events,
        vec![
            (0, 0, 0, 0, Some(path_string(&archive_path)), 0, 0),
            (0, 11, 0, 3, None, 0, 0),
            (0, 11, 0, 3, note.clone(), 0, 5),
            (5, 11, 0, 3, note.clone(), 5, 5),
            (5, 11, 0, 3, note.clone(), 0, 0),
            (5, 11, 1, 3, note, 0, 0),
            (5, 11, 2, 3, folder, 0, 0),
            (5, 11, 2, 3, nested.clone(), 0, 6),
            (11, 11, 2, 3, nested.clone(), 6, 6),
            (11, 11, 2, 3, nested.clone(), 0, 0),
            (11, 11, 3, 3, nested, 0, 0),
            (11, 11, 3, 3, None, 0, 0),
        ]
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn measuring_the_sources_is_told_as_counting_before_the_totals_go_out() {
    let root = test_root("create-counting");
    let _ = fs::remove_dir_all(&root);
    let source = write_nested_source(&root);
    let archive_path = root.join("counted.zip");
    let events = std::cell::RefCell::new(Vec::new());

    crate::archive::pack_staged(
        &[path_string(&source)],
        &path_string(&archive_path),
        false,
        &PackOptions::default(),
        None,
        |counting| events.borrow_mut().push(format!("counting {counting}")),
        |progress| {
            events.borrow_mut().push(format!(
                "{} of {}",
                progress.processed_entries, progress.total_entries
            ));
        },
        || false,
    )
    .expect("create archive");

    let events = events.into_inner();
    assert_eq!(
        events[..4],
        ["0 of 0", "counting true", "counting false", "0 of 6"]
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| event.starts_with("counting"))
            .count(),
        2
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn creating_without_the_top_level_folder_counts_only_its_children() {
    let root = test_root("create-progress-flat");
    let _ = fs::remove_dir_all(&root);
    let source = write_nested_source(&root);

    for (format, name) in [
        (PackFormat::Zip, "flat.zip"),
        (PackFormat::Tar, "flat.tar"),
        (PackFormat::TarGz, "flat.tar.gz"),
        (PackFormat::TarZst, "flat.tar.zst"),
        (PackFormat::SevenZ, "flat.7z"),
    ] {
        let mut last = None;
        let mut totals = None;
        pack(
            &[path_string(&source)],
            &path_string(&root.join(name)),
            false,
            &PackOptions {
                format,
                include_top_level_directory: false,
                ..PackOptions::default()
            },
            |progress| {
                if totals.is_none() && progress.total_entries > 0 {
                    totals = Some((progress.total_bytes, progress.total_entries));
                }
                last = Some(progress_tuple(&progress));
            },
            || false,
        )
        .expect("create flat archive");

        // top.txt, nested/, nested/inner.txt, nested/deeper/, nested/deeper/leaf.txt
        assert_eq!(totals, Some((27, 5)), "{name}");
        assert_eq!(last, Some((27, 27, 5, 5, None, 0, 0)), "{name}");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn extracting_a_zip_reports_measured_totals_through_progress() {
    let root = test_root("extract-progress");
    let _ = fs::remove_dir_all(&root);
    let archive_path = write_two_file_zip(&root);
    let output_root = root.join("out");
    let mut events = Vec::new();

    let extracted = unpack(
        &[path_string(&archive_path)],
        &path_string(&output_root),
        |_| None,
        |progress| events.push(progress_tuple(&progress)),
        || false,
    )
    .expect("extract archive");

    let target = output_root.join("bundle");
    assert_eq!(extracted, vec![path_string(&target)]);
    let note = Some(path_string(&target.join("note.txt")));
    let folder = Some(format!("{}/", path_string(&target.join("folder"))));
    let nested = Some(path_string(&target.join("folder").join("nested.txt")));
    assert_eq!(
        events,
        vec![
            (0, 0, 0, 0, Some(path_string(&output_root)), 0, 0),
            (0, 11, 0, 3, None, 0, 0),
            (0, 11, 0, 3, note.clone(), 0, 5),
            (5, 11, 0, 3, note.clone(), 5, 5),
            (5, 11, 0, 3, note.clone(), 0, 0),
            (5, 11, 1, 3, note, 0, 0),
            (5, 11, 2, 3, folder, 0, 0),
            (5, 11, 2, 3, nested.clone(), 0, 6),
            (11, 11, 2, 3, nested.clone(), 6, 6),
            (11, 11, 2, 3, nested.clone(), 0, 0),
            (11, 11, 3, 3, nested, 0, 0),
            (11, 11, 3, 3, None, 0, 0),
        ]
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn extracting_each_format_ends_with_processed_equal_to_measured_totals() {
    let root = test_root("extract-progress-formats");
    let _ = fs::remove_dir_all(&root);
    let source = write_nested_source(&root);

    for (format, name, expected_entries) in [
        (PackFormat::Zip, "bundle.zip", 6),
        (PackFormat::Tar, "bundle.tar", 6),
        (PackFormat::TarGz, "bundle.tar.gz", 6),
        (PackFormat::TarZst, "bundle.tar.zst", 6),
        (PackFormat::SevenZ, "bundle.7z", 6),
    ] {
        pack_quietly(
            &[path_string(&source)],
            &path_string(&root.join(name)),
            &PackOptions {
                format,
                ..PackOptions::default()
            },
        )
        .expect("create archive");

        let mut totals = None;
        let mut last = None;
        unpack(
            &[path_string(&root.join(name))],
            &path_string(&root.join("out")),
            |_| None,
            |progress| {
                if totals.is_none() && progress.total_entries > 0 {
                    totals = Some((progress.total_bytes, progress.total_entries));
                }
                last = Some(progress_tuple(&progress));
            },
            || false,
        )
        .expect("extract archive");

        assert_eq!(totals, Some((27, expected_entries)), "{name}");
        assert_eq!(
            last,
            Some((27, 27, expected_entries, expected_entries, None, 0, 0)),
            "{name}"
        );
        fs::remove_dir_all(root.join("out")).expect("clear output");
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cancels_archive_before_creating_output() {
    let root = test_root("cancel");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).expect("create test root");
    fs::write(root.join("note.txt"), "hello").expect("write source file");

    let archive_path = root.join("cancelled.zip");
    let error = pack(
        &[path_string(&root.join("note.txt"))],
        &path_string(&archive_path),
        false,
        &PackOptions::default(),
        |_| {},
        || true,
    )
    .expect_err("cancelled archive should fail");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert!(!archive_path.exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cancelling_a_zip_create_after_the_first_entry_removes_the_partial_archive() {
    let root = test_root("cancel-zip-create");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("folder")).expect("create test directories");
    fs::write(root.join("note.txt"), "hello").expect("write note");
    fs::write(root.join("folder").join("nested.txt"), "nested").expect("write nested");
    let archive_path = root.join("bundle.zip");
    let cancel = std::cell::Cell::new(false);

    let error = pack(
        &[
            path_string(&root.join("note.txt")),
            path_string(&root.join("folder")),
        ],
        &path_string(&archive_path),
        false,
        &PackOptions::default(),
        |progress| {
            if progress.processed_entries >= 1 {
                cancel.set(true);
            }
        },
        || cancel.get(),
    )
    .expect_err("create should be cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.path, Some(path_string(&root.join("folder"))));
    assert!(!archive_path.exists());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn a_cancel_partway_through_a_file_stops_every_format_and_leaves_nothing() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::{Duration, Instant};

    for format in [
        PackFormat::Zip,
        PackFormat::Tar,
        PackFormat::TarGz,
        PackFormat::TarZst,
        PackFormat::SevenZ,
    ] {
        let root = test_root(&format!("cancel-mid-file-{}", format.extension()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create test directory");
        let big = root.join("big.bin");
        fs::write(&big, vec![7_u8; 1 << 20]).expect("write a 1 MiB file");
        let archive = root.join(format!("bundle.{}", format.extension()));
        // Each read of the file asks first, so the fifth answer lands in it.
        let asked = Arc::new(AtomicUsize::new(0));
        let run = {
            let (sources, destination) = (vec![path_string(&big)], path_string(&archive));
            let asked = asked.clone();
            let options = PackOptions {
                format,
                ..PackOptions::default()
            };
            thread::spawn(move || {
                pack(
                    &sources,
                    &destination,
                    false,
                    &options,
                    |_| {},
                    || asked.fetch_add(1, Ordering::SeqCst) >= 4,
                )
            })
        };

        let deadline = Instant::now() + Duration::from_secs(20);
        while !run.is_finished() {
            assert!(
                Instant::now() < deadline,
                "{format:?}: the cancel never stopped it"
            );
            thread::sleep(Duration::from_millis(10));
        }
        let error = run
            .join()
            .expect("the pack thread ends")
            .expect_err("the pack was cancelled");

        assert_eq!(error.kind, ErrorKind::Cancelled, "{format:?}: {error:?}");
        let left = fs::read_dir(&root)
            .expect("read test directory")
            .map(|entry| entry.expect("entry").file_name())
            .collect::<Vec<_>>();
        assert_eq!(left, vec!["big.bin"], "{format:?} left a partial archive");
        let _ = fs::remove_dir_all(&root);
    }
}
