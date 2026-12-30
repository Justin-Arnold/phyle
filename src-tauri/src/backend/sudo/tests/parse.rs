use super::record;
use crate::backend::sudo::parse::{
    birth_time, find_kind, listing, mode, nul_split, stat_kind, timestamp, whole, Stat,
};
use crate::error::ErrorKind;
use crate::model::EntryKind;

#[test]
fn find_output_becomes_one_entry_per_nine_fields() {
    let mut stdout = record(&[
        "notes.txt",
        "/srv/notes.txt",
        "f",
        "f",
        "42",
        "1700000000.1234567890",
        "644",
        "root",
        "root",
    ]);
    stdout.extend(record(&[
        ".config",
        "/srv/.config",
        "d",
        "d",
        "4096",
        "1700000001.5",
        "755",
        "root",
        "wheel",
    ]));

    let entries = listing(&stdout).expect("listing parses");

    assert_eq!(entries.len(), 2);
    let file = &entries[0];
    assert_eq!(file.name, "notes.txt");
    assert_eq!(file.path, "/srv/notes.txt");
    assert_eq!(file.kind, EntryKind::File);
    assert_eq!(file.size, Some(42));
    assert_eq!(file.modified_at, Some(1_700_000_000));
    assert!(!file.is_hidden);
    assert!(!file.is_symlink);
    assert!(!file.is_readonly);
    assert_eq!(file.tag_color, None);
    assert_eq!(file.error, None);

    let folder = &entries[1];
    assert_eq!(folder.name, ".config");
    assert_eq!(folder.kind, EntryKind::Directory);
    assert_eq!(folder.size, None, "folders carry no size");
    assert_eq!(folder.modified_at, Some(1_700_000_001));
    assert!(folder.is_hidden);
}

#[test]
fn find_entries_keep_the_order_find_printed_them_in() {
    let mut stdout = record(&["b", "/b", "f", "f", "1", "1", "644", "u", "g"]);
    stdout.extend(record(&["a", "/a", "d", "d", "1", "1", "755", "u", "g"]));

    let names = listing(&stdout)
        .expect("listing parses")
        .into_iter()
        .map(|entry| entry.name)
        .collect::<Vec<_>>();

    assert_eq!(names, vec!["b", "a"]);
}

#[test]
fn a_symlink_in_a_find_listing_takes_its_target_kind_but_stays_a_symlink() {
    let mut stdout = record(&["to-dir", "/x/to-dir", "l", "d", "7", "1", "777", "u", "g"]);
    stdout.extend(record(&[
        "to-file",
        "/x/to-file",
        "l",
        "f",
        "8",
        "1",
        "777",
        "u",
        "g",
    ]));
    stdout.extend(record(&[
        "dangling",
        "/x/dangling",
        "l",
        "N",
        "9",
        "1",
        "777",
        "u",
        "g",
    ]));
    stdout.extend(record(&[
        "looping",
        "/x/looping",
        "l",
        "L",
        "9",
        "1",
        "777",
        "u",
        "g",
    ]));

    let entries = listing(&stdout).expect("listing parses");

    assert_eq!(entries[0].kind, EntryKind::Directory);
    assert_eq!(entries[0].size, None);
    assert!(entries[0].is_symlink);
    assert_eq!(entries[1].kind, EntryKind::File);
    assert_eq!(
        entries[1].size,
        Some(8),
        "the size is the link's own %s, not the target's"
    );
    assert!(entries[1].is_symlink);
    assert_eq!(entries[2].kind, EntryKind::Symlink);
    assert!(entries[2].is_symlink);
    assert_eq!(entries[3].kind, EntryKind::Symlink);
}

#[test]
fn an_empty_find_listing_is_an_empty_folder() {
    assert!(listing(b"").expect("empty parses").is_empty());
}

#[test]
fn a_find_listing_with_a_missing_field_fails_to_parse() {
    let stdout = record(&["a", "/a", "f", "f", "1", "1", "644", "u"]);

    let error = listing(&stdout).expect_err("eight fields is not a record");

    assert_eq!(error.kind, ErrorKind::SudoOutput);
    assert_eq!(error.message, "Unable to parse elevated directory listing.");
    assert_eq!(error.path, None);
}

#[test]
fn an_empty_field_in_a_find_listing_keeps_the_fields_after_it_in_place() {
    let mut stdout = record(&["a", "/a", "f", "f", "1", "1", "644", "u", ""]);
    stdout.extend(record(&["b", "/b", "d", "d", "2", "2", "755", "", "g"]));

    let entries = listing(&stdout).expect("blank owner and group parse");

    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "a");
    assert_eq!(entries[1].name, "b");
    assert_eq!(entries[1].kind, EntryKind::Directory);
}

#[test]
fn a_find_listing_with_a_bad_file_size_fails_but_a_bad_folder_size_is_ignored() {
    let file = record(&["a", "/a", "f", "f", "big", "1", "644", "u", "g"]);
    let error = listing(&file).expect_err("file size must be numeric");
    assert_eq!(error.kind, ErrorKind::SudoOutput);
    assert!(error
        .message
        .starts_with("Unable to parse numeric sudo output: "));

    let folder = record(&["a", "/a", "d", "d", "big", "1", "755", "u", "g"]);
    let entries = listing(&folder).expect("folder size is never read");
    assert_eq!(entries[0].size, None);
}

#[test]
fn a_find_listing_with_a_bad_mode_fails_and_a_bad_time_is_dropped() {
    let bad_mode = record(&["a", "/a", "f", "f", "1", "1", "rw-", "u", "g"]);
    let error = listing(&bad_mode).expect_err("mode must be octal");
    assert_eq!(error.kind, ErrorKind::SudoOutput);
    assert!(error
        .message
        .starts_with("Unable to parse sudo permissions: "));

    let bad_time = record(&["a", "/a", "f", "f", "1", "soon", "444", "u", "g"]);
    let entries = listing(&bad_time).expect("time is optional");
    assert_eq!(entries[0].modified_at, None);
    assert!(entries[0].is_readonly);
}

#[test]
fn stat_output_fills_every_metadata_field() {
    let stdout = record(&[
        "regular file",
        "1234",
        "1700000000",
        "1600000000",
        "1700000500",
        "4755",
        "root",
        "wheel",
        "0",
        "10",
    ]);

    let stat = Stat::parse(&stdout).expect("stat parses");

    assert_eq!(stat.kind, EntryKind::File);
    assert_eq!(stat.size, 1234);
    assert_eq!(stat.modified_at, Some(1_700_000_000));
    assert_eq!(stat.created_at, Some(1_600_000_000));
    assert_eq!(stat.accessed_at, Some(1_700_000_500));
    assert_eq!(stat.mode, 0o4755);
    assert_eq!(stat.owner_name.as_deref(), Some("root"));
    assert_eq!(stat.group_name.as_deref(), Some("wheel"));
    assert_eq!(stat.uid, Some(0));
    assert_eq!(stat.gid, Some(10));
}

#[test]
fn stat_output_drops_unknown_names_bad_ids_and_a_zero_birth_time() {
    let stdout = record(&[
        "directory",
        "4096",
        "1700000000.5",
        "0",
        "later",
        "755",
        "UNKNOWN",
        " ",
        "-1",
        "4294967296",
    ]);

    let stat = Stat::parse(&stdout).expect("stat parses");

    assert_eq!(stat.kind, EntryKind::Directory);
    assert_eq!(stat.size, 4096);
    assert_eq!(
        stat.modified_at, None,
        "%Y is read as a whole number, so a fraction drops it"
    );
    assert_eq!(stat.created_at, None);
    assert_eq!(stat.accessed_at, None);
    assert_eq!(stat.owner_name, None);
    assert_eq!(stat.group_name, None);
    assert_eq!(stat.uid, None);
    assert_eq!(stat.gid, None);
}

#[test]
fn stat_output_needs_exactly_ten_fields() {
    let short = record(&["regular file", "1", "1", "1", "1", "644", "u", "g", "1"]);
    let error = Stat::parse(&short).err().expect("nine fields fail");
    assert_eq!(error.kind, ErrorKind::SudoOutput);
    assert_eq!(error.message, "Unable to parse elevated file metadata.");

    let long = record(&[
        "regular file",
        "1",
        "1",
        "1",
        "1",
        "644",
        "u",
        "g",
        "1",
        "1",
        "extra",
    ]);
    assert!(Stat::parse(&long).is_err());
}

#[test]
fn stat_output_with_a_bad_size_or_mode_fails() {
    let bad_size = record(&[
        "regular file",
        "lots",
        "1",
        "1",
        "1",
        "644",
        "u",
        "g",
        "1",
        "1",
    ]);
    assert_eq!(
        Stat::parse(&bad_size).err().expect("size must parse").kind,
        ErrorKind::SudoOutput
    );

    let bad_mode = record(&[
        "regular file",
        "1",
        "1",
        "1",
        "1",
        "999",
        "u",
        "g",
        "1",
        "1",
    ]);
    assert_eq!(
        Stat::parse(&bad_mode).err().expect("mode must parse").kind,
        ErrorKind::SudoOutput
    );
}

#[test]
fn nul_fields_split_on_each_nul_and_keep_empty_fields() {
    assert_eq!(nul_split(b"a\0\0b\0"), vec!["a", "", "b"]);
    assert_eq!(nul_split(b"no-terminator"), vec!["no-terminator"]);
    assert_eq!(nul_split(b""), Vec::<String>::new());
    assert_eq!(nul_split(b"\xff\0ok"), vec!["\u{fffd}", "ok"]);
    assert_eq!(nul_split(b" \0"), vec![" "], "whitespace is not empty");
}

#[test]
fn whole_numbers_are_trimmed_and_must_fit() {
    assert_eq!(whole::<u64>(" 42\n").expect("trimmed"), 42);
    assert_eq!(whole::<u64>("18446744073709551615").expect("max"), u64::MAX);
    assert!(whole::<u64>("18446744073709551616").is_err());
    assert!(whole::<u64>("-1").is_err());
    assert!(whole::<u64>("").is_err());
    assert!(whole::<u64>("1.5").is_err());

    let error = whole::<u64>("x").expect_err("not a number");
    assert_eq!(error.kind, ErrorKind::SudoOutput);
    assert_eq!(
        error.message,
        "Unable to parse numeric sudo output: invalid digit found in string"
    );
    assert_eq!(error.path, None);

    assert_eq!(whole::<u32>(" 7 ").expect("trimmed"), 7);
    assert_eq!(whole::<u32>("4294967295").expect("max"), u32::MAX);
    assert!(whole::<u32>("4294967296").is_err());
    assert_eq!(
        whole::<u32>("x").expect_err("not a number").message,
        "Unable to parse numeric sudo output: invalid digit found in string"
    );
}

#[test]
fn modes_are_read_as_trimmed_octal() {
    assert_eq!(mode("755").expect("octal"), 0o755);
    assert_eq!(mode(" 4755\n").expect("special bits"), 0o4755);
    assert_eq!(mode("0").expect("zero"), 0);
    assert!(mode("8").is_err());
    assert!(mode("").is_err());

    let error = mode("rwx").expect_err("not octal");
    assert_eq!(error.kind, ErrorKind::SudoOutput);
    assert_eq!(
        error.message,
        "Unable to parse sudo permissions: invalid digit found in string"
    );
}

#[test]
fn timestamps_keep_whole_seconds_before_the_first_dot() {
    assert_eq!(timestamp("1700000000"), Some(1_700_000_000));
    assert_eq!(timestamp("1700000000.999"), Some(1_700_000_000));
    assert_eq!(timestamp(" 12.9 "), Some(12));
    assert_eq!(timestamp("12.3.4"), Some(12));
    assert_eq!(timestamp(".5"), None);
    assert_eq!(timestamp("-5"), None);
    assert_eq!(timestamp(""), None);
    assert_eq!(timestamp("-"), None);
}

#[test]
fn a_birth_time_of_zero_or_unknown_is_no_birth_time() {
    assert_eq!(birth_time("0"), None);
    assert_eq!(birth_time("0.000"), None);
    assert_eq!(birth_time("-"), None);
    assert_eq!(birth_time(""), None);
    assert_eq!(birth_time("1"), Some(1));
    assert_eq!(birth_time("1600000000.7"), Some(1_600_000_000));
}

#[test]
fn find_types_map_to_kinds_and_links_take_only_a_file_or_folder_target() {
    assert_eq!(find_kind("d", "d"), EntryKind::Directory);
    assert_eq!(find_kind("f", "f"), EntryKind::File);
    assert_eq!(find_kind("f", "d"), EntryKind::File);
    assert_eq!(find_kind("l", "d"), EntryKind::Directory);
    assert_eq!(find_kind("l", "f"), EntryKind::File);
    assert_eq!(find_kind("l", "l"), EntryKind::Symlink);
    assert_eq!(find_kind("l", "N"), EntryKind::Symlink);
    assert_eq!(find_kind("l", "L"), EntryKind::Symlink);
    assert_eq!(find_kind("l", "p"), EntryKind::Symlink);
    assert_eq!(find_kind("p", "p"), EntryKind::Other);
    assert_eq!(find_kind("s", "s"), EntryKind::Other);
    assert_eq!(find_kind("D", "D"), EntryKind::Other);
    assert_eq!(find_kind("", ""), EntryKind::Other);
}

#[test]
fn stat_types_map_to_kinds_by_substring_ignoring_case() {
    assert_eq!(stat_kind("directory"), EntryKind::Directory);
    assert_eq!(stat_kind("Directory"), EntryKind::Directory);
    assert_eq!(stat_kind("regular file"), EntryKind::File);
    assert_eq!(stat_kind("regular empty file"), EntryKind::File);
    assert_eq!(stat_kind("symbolic link"), EntryKind::Symlink);
    assert_eq!(stat_kind("fifo"), EntryKind::Other);
    assert_eq!(stat_kind("socket"), EntryKind::Other);
    assert_eq!(stat_kind("character special file"), EntryKind::Other);
    assert_eq!(stat_kind(""), EntryKind::Other);
}

#[test]
fn file_identity_is_not_lost_in_elevated_listings() {
    let mut stdout = record(&["bad", "/bad", "f", "f", "8", "0", "644", "root", "root"]);
    stdout[0] = 0xff;
    stdout[5] = 0xff;
    assert_eq!(listing(&stdout).unwrap_err().kind, ErrorKind::InvalidPath);
    stdout.extend(record(&[
        "�ad", "/�ad", "f", "f", "4", "0", "644", "root", "root",
    ]));
    let entries = listing(&stdout).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].path, "/�ad");
    assert_eq!(entries[0].size, Some(4));
}
