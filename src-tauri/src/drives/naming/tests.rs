//! Tests for drive names, detail lines and byte counts.

use super::*;

fn udev(pairs: &[(&str, &str)]) -> Udev {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[test]
fn byte_counts_format_with_binary_units_and_one_decimal_below_100() {
    assert_eq!(size_text(0), "0 bytes");
    assert_eq!(size_text(1023), "1023 bytes");
    assert_eq!(size_text(1024), "1.0 KB");
    assert_eq!(size_text(1536), "1.5 KB");
    assert_eq!(size_text(10 * 1024), "10.0 KB");
    assert_eq!(size_text(100 * 1024), "100 KB");
    assert_eq!(size_text(1024 * 1024 - 1), "1024 KB");
    assert_eq!(size_text(1024 * 1024), "1.0 MB");
    assert_eq!(size_text(5 * 1024 * 1024 * 1024), "5.0 GB");
    assert_eq!(size_text(256_060_514_304), "238 GB");
    assert_eq!(size_text(1024_u64.pow(4)), "1.0 TB");
    assert_eq!(size_text(1024_u64.pow(5)), "1024 TB");
    assert_eq!(size_text(u64::MAX), "16777216 TB");
}

#[test]
fn attached_details_give_the_size_and_state() {
    assert_eq!(
        State::Locked.detail(Some(2048)).as_deref(),
        Some("2.0 KB • Encrypted • Locked")
    );
    assert_eq!(
        State::Locked.detail(None).as_deref(),
        Some("Encrypted • Locked")
    );
    assert_eq!(
        State::Unlocked.detail(Some(2048)).as_deref(),
        Some("2.0 KB • Encrypted • Unlocked")
    );
    assert_eq!(
        State::Unmounted.detail(None).as_deref(),
        Some("Not mounted")
    );
    assert_eq!(
        State::Mounted(Path::new("/phyle-test-missing-mount"))
            .detail(Some(2048))
            .as_deref(),
        Some("2.0 KB mounted")
    );
    assert_eq!(
        State::Mounted(Path::new("/phyle-test-missing-mount")).detail(None),
        None
    );
}

#[test]
fn mounted_volumes_are_named_after_their_folder_or_else_their_source() {
    assert_eq!(
        mounted_name(Path::new("/run/media/user/USB Stick"), "/dev/sdb1"),
        "USB Stick"
    );
    assert_eq!(mounted_name(Path::new("/"), "/dev/sdb1"), "/dev/sdb1");
    assert_eq!(mounted_name(Path::new("/mnt/.."), "/dev/sdb1"), "/dev/sdb1");
}

#[test]
fn attached_volumes_are_named_by_label_then_partition_name_then_model() {
    assert_eq!(
        attached_name(
            "sdb1",
            &udev(&[
                ("ID_FS_LABEL", " MY_DISK "),
                ("ID_PART_ENTRY_NAME", "part"),
                ("ID_MODEL", "model"),
            ])
        ),
        "MY DISK"
    );
    assert_eq!(
        attached_name(
            "sdb1",
            &udev(&[("ID_PART_ENTRY_NAME", "Data_Part"), ("ID_MODEL", "model")])
        ),
        "Data Part"
    );
    assert_eq!(
        attached_name("sdb1", &udev(&[("ID_MODEL", "SanDisk_Ultra")])),
        "SanDisk Ultra"
    );
    assert_eq!(attached_name("sdb1", &Udev::default()), "sdb1");
}

#[test]
fn a_blank_volume_label_falls_back_to_the_model() {
    assert_eq!(
        attached_name(
            "sdb1",
            &udev(&[("ID_FS_LABEL", "  "), ("ID_MODEL", "SanDisk_Ultra")])
        ),
        "SanDisk Ultra"
    );
    assert_eq!(
        attached_name("sdb1", &udev(&[("ID_FS_LABEL", ""), ("ID_MODEL", "_")])),
        "sdb1"
    );
}

#[test]
fn udev_names_read_underscores_as_spaces() {
    assert_eq!(readable("  Some_Model_Name "), "Some Model Name");
}
