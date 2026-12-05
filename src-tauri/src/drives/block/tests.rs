//! Tests for udev records and block device names.

use super::*;

fn udev(pairs: &[(&str, &str)]) -> Udev {
    pairs
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
}

#[test]
fn udev_properties_mark_an_encrypted_volume() {
    assert!(udev(&[("ID_FS_TYPE", "crypto_LUKS"), ("ID_FS_USAGE", "crypto")]).is_encrypted());
}

#[test]
fn encrypted_udev_properties_are_recognised_by_usage_or_type() {
    assert!(udev(&[("ID_FS_USAGE", "CRYPTO")]).is_encrypted());
    assert!(udev(&[("ID_FS_TYPE", "LUKS2")]).is_encrypted());
    assert!(udev(&[("ID_FS_TYPE", "cryptofs")]).is_encrypted());
    assert!(!udev(&[("ID_FS_USAGE", "filesystem"), ("ID_FS_TYPE", "ext4")]).is_encrypted());
    assert!(!udev(&[("ID_FS_TYPE", "BitLocker")]).is_encrypted());
    assert!(!udev(&[("ID_FS_TYPE", "VeraCrypt")]).is_encrypted());
    assert!(!Udev::default().is_encrypted());
}

#[test]
fn udev_records_yield_their_decoded_e_properties() {
    let record = udev(&[
        ("ID_FS_LABEL", "My Disk"),
        ("ID_FS_TYPE", "ext4"),
        ("ID_BUS", "usb"),
    ]);

    assert_eq!(
        Udev::parse("S:disk/by-label/My\\x20Disk\nE:ID_FS_LABEL=My\\x20Disk\nE:ID_FS_TYPE=ext4\nE:ID_BUS=usb\nG:systemd\nE:broken\n"),
        record
    );
    assert!(record.is_usb());
    assert_eq!(record.fs_type(), Some("ext4"));
    assert_eq!(udev(&[("ID_FS_TYPE", "")]).fs_type(), None);
}

#[test]
fn udev_values_decode_hex_escapes() {
    assert_eq!(decode("My\\x20Disk"), "My Disk");
    assert_eq!(decode("USB\\x20Flash\\x2fDrive"), "USB Flash/Drive");
    assert_eq!(decode("upper\\x2Fcase"), "upper/case");
    assert_eq!(decode("\\x20"), " ");
    assert_eq!(decode("plain"), "plain");
    assert_eq!(decode(""), "");
}

#[test]
fn incomplete_or_invalid_udev_escapes_are_kept_literally() {
    assert_eq!(decode("end\\x2"), "end\\x2");
    assert_eq!(decode("bad\\xZZ"), "bad\\xZZ");
    assert_eq!(decode("no\\y20"), "no\\y20");
    assert_eq!(decode("\\"), "\\");
}

#[test]
fn udev_escapes_that_make_invalid_utf8_become_replacement_characters() {
    assert_eq!(decode("a\\xffb"), "a\u{FFFD}b");
    assert_eq!(decode("caf\\xc3\\xa9"), "caf\u{e9}");
}

#[test]
fn loop_ram_zram_and_device_mapper_block_devices_are_skipped_by_prefix() {
    for name in ["loop0", "loopback", "ram0", "ramdisk", "zram0", "dm-0"] {
        assert!(Block::named(name).is_virtual(), "{name}");
    }

    for name in ["sda", "sdb1", "nvme0n1", "sr0", "dm", "mmcblk0p1", ""] {
        assert!(!Block::named(name).is_virtual(), "{name}");
    }
}

#[test]
fn device_names_are_the_last_path_component() {
    let name = |device: &str| Block::of(device).map(|block| block.name);

    assert_eq!(name("/dev/sdb1").as_deref(), Some("sdb1"));
    assert_eq!(name("/dev/mapper/luks-1234").as_deref(), Some("luks-1234"));
    assert_eq!(name("/dev/").as_deref(), Some("dev"));
    assert_eq!(name("/"), None);
    assert_eq!(name(""), None);
    assert_eq!(Block::named("sdb1").dev_path(), "/dev/sdb1");
}

#[test]
fn block_device_candidates_add_the_name_without_its_partition_number() {
    let names = |name: &str| Block::named(name).with_disk_name();

    assert_eq!(names("sdb1"), vec!["sdb", "sdb1"]);
    assert_eq!(names("sda"), vec!["sda"]);
    assert_eq!(names("nvme0n1p2"), vec!["nvme0n1", "nvme0n1p2"]);
    assert_eq!(names("mmcblk0p1"), vec!["mmcblk0", "mmcblk0p1"]);
    assert_eq!(names("nvme0n1"), vec!["nvme0n", "nvme0n1"]);
    assert_eq!(names("123"), vec!["123"]);
}
