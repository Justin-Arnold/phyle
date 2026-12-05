//! Tests for reading the mount table and matching its devices.

use super::*;
use crate::paths;

const SAMPLE: &str = "\
22 28 0:21 / /proc rw,nosuid - proc proc rw
24 28 0:6 / /dev rw,nosuid - devtmpfs devtmpfs rw
26 28 0:23 / /tmp rw,nosuid - tmpfs tmpfs rw
28 1 254:3 / / rw,relatime - btrfs /dev/nvme0n1p3 rw,subvol=/root
30 28 254:3 /home /home rw,relatime - btrfs /dev/nvme0n1p3 rw,subvol=/home
40 28 8:1 / /mnt/backup rw,relatime - ext4 /dev/sda1 rw";

fn source_under(mountinfo: &str, target: &str) -> Option<String> {
    MountTable::parse(mountinfo).source_under(Path::new(target))
}

fn point_and_source(line: &str) -> Option<(String, Option<String>)> {
    Mount::parse(line).map(|mount| (mount.point, mount.source))
}

fn pair(point: &str, source: &str) -> Option<(String, Option<String>)> {
    Some((point.to_string(), Some(source.to_string())))
}

fn mount_pair(device: &str, point: &str) -> (String, String) {
    (device.to_string(), point.to_string())
}

fn mounts_of(mountinfo: &str, devices: &[&str]) -> Vec<(String, String)> {
    let devices = devices
        .iter()
        .map(|device| device.to_string())
        .collect::<Vec<_>>();
    MountTable::parse(mountinfo).mounts_of(&devices)
}

#[test]
fn mountinfo_lines_yield_the_mount_point_and_source() {
    assert_eq!(
        point_and_source("28 1 254:3 / / rw,relatime - btrfs /dev/nvme0n1p3 rw,subvol=/root"),
        pair("/", "/dev/nvme0n1p3")
    );
}

#[test]
fn mountinfo_lines_with_optional_fields_still_find_the_source() {
    assert_eq!(
        point_and_source(
            "36 35 98:0 /mnt1 /mnt2 rw,noatime master:1 shared:2 - ext3 /dev/root rw,errors=continue"
        ),
        pair("/mnt2", "/dev/root")
    );
}

#[test]
fn mountinfo_lines_unescape_both_mount_point_and_source() {
    assert_eq!(
        point_and_source(r"40 28 8:1 / /mnt/a\040b rw - ext4 /dev/disk/by-label/My\040Disk rw"),
        pair("/mnt/a b", "/dev/disk/by-label/My Disk")
    );
}

#[test]
fn mountinfo_lines_missing_the_separator_or_fields_are_skipped() {
    assert_eq!(point_and_source(""), None);
    assert_eq!(
        point_and_source("28 1 254:3 / / rw btrfs /dev/sda1 rw"),
        None
    );
    assert_eq!(point_and_source("28 1 254:3 / - btrfs /dev/sda1 rw"), None);
    assert_eq!(
        point_and_source("28 1 254:3 / /x rw - btrfs"),
        Some(("/x".to_string(), None)),
        "a mount without a source has none"
    );
    assert_eq!(
        source_under("28 1 254:3 / /x rw - btrfs", "/x/file"),
        None,
        "and is never picked as the source of a path"
    );
}

#[test]
fn picks_longest_matching_mount_source() {
    // /home wins over / for a path inside it.
    assert_eq!(
        source_under(SAMPLE, "/home/user/file.txt").as_deref(),
        Some("/dev/nvme0n1p3")
    );
    assert_eq!(
        source_under(SAMPLE, "/mnt/backup/data").as_deref(),
        Some("/dev/sda1")
    );
    // A path with no mount of its own falls back to the root device.
    assert_eq!(
        source_under(SAMPLE, "/var/log/app").as_deref(),
        Some("/dev/nvme0n1p3")
    );
    assert_eq!(
        source_under(SAMPLE, "/tmp/scratch").as_deref(),
        Some("tmpfs")
    );
}

#[test]
fn prefix_matching_respects_path_boundaries() {
    // "/home" must not match "/home-backup".
    assert_eq!(
        source_under(SAMPLE, "/home-backup/x").as_deref(),
        Some("/dev/nvme0n1p3"),
        "should fall back to root, not the /home mount"
    );
}

#[test]
fn unescapes_mount_points_with_spaces() {
    let line = "30 28 254:3 /home /mnt/my\\040drive rw,relatime - ext4 /dev/sdb1 rw";
    assert_eq!(
        source_under(line, "/mnt/my drive/file").as_deref(),
        Some("/dev/sdb1")
    );
}

#[test]
fn stacked_mounts_on_the_same_point_resolve_to_the_first_listed() {
    let mountinfo = "\
28 1 8:1 / / rw - ext4 /dev/sda1 rw
40 28 8:17 / /data rw - ext4 /dev/sdb1 rw
41 40 8:33 / /data rw - ext4 /dev/sdc1 rw";

    assert_eq!(
        source_under(mountinfo, "/data/file").as_deref(),
        Some("/dev/sdb1")
    );
}

#[test]
fn no_mount_source_is_found_without_a_matching_mount() {
    assert_eq!(source_under("", "/x"), None);
    assert_eq!(
        source_under("40 28 8:1 / /mnt/backup rw - ext4 /dev/sda1 rw", "/home/x"),
        None
    );
    assert_eq!(source_under(SAMPLE, "relative/path"), None);
}

#[test]
fn mount_prefixes_match_whole_path_components() {
    assert!(is_under("/anything/at/all", "/"));
    assert!(!is_under("relative", "/"));
    assert!(is_under("/home", "/home"));
    assert!(is_under("/home/user", "/home"));
    assert!(!is_under("/home2", "/home"));
    assert!(!is_under("/home/user", "/home/"));
}

#[test]
fn eject_candidates_gather_their_mount_points() {
    let mountinfo = "\
36 25 8:17 / /run/media/user/USB\\040One rw,relatime - ext4 /dev/sdb1 rw
37 25 8:18 / /run/media/user/USB\\040Two rw,relatime - ext4 /dev/sdb2 rw
38 25 0:50 / /run/user/1000/doc rw,nosuid - fuse.portal portal rw
";

    assert_eq!(
        mounts_of(mountinfo, &["/dev/sdb1", "/dev/sdb2"]),
        vec![
            mount_pair("/dev/sdb1", "/run/media/user/USB One"),
            mount_pair("/dev/sdb2", "/run/media/user/USB Two"),
        ]
    );
}

#[test]
fn mounted_paths_for_candidates_skip_non_device_sources_and_repeats() {
    let mountinfo = "\
36 25 8:17 / /run/media/user/A rw - ext4 /dev/sdx1 rw
36 25 8:17 / /run/media/user/A rw - ext4 /dev/sdx1 rw
37 25 8:17 /sub /srv/bind rw - ext4 /dev/sdx1 rw
38 25 0:50 / /run/user/1000/doc rw - fuse.portal portal rw
not a mountinfo line
39 25 8:18 / /run/media/user/B rw - ext4 /dev/sdx2 rw
";

    assert_eq!(
        mounts_of(mountinfo, &["/dev/sdx1"]),
        vec![
            mount_pair("/dev/sdx1", "/run/media/user/A"),
            mount_pair("/dev/sdx1", "/srv/bind"),
        ]
    );
    assert!(mounts_of(mountinfo, &["/dev/sdx9"]).is_empty());
    assert!(mounts_of(mountinfo, &[]).is_empty());
}

#[test]
fn mounted_paths_for_candidates_match_btrfs_sources_with_a_subvolume_suffix() {
    let mountinfo = "\
40 25 0:33 /@home /home rw - btrfs /dev/sdx3[/@home] rw
41 25 0:33 /@data /srv/data\\040files rw - btrfs /dev/sdx3[/@data] rw
";

    assert_eq!(
        mounts_of(mountinfo, &["/dev/sdx3[/@other]"]),
        vec![
            mount_pair("/dev/sdx3", "/home"),
            mount_pair("/dev/sdx3", "/srv/data files"),
        ]
    );
}

#[test]
fn device_paths_match_ignoring_a_subvolume_suffix_or_through_symlinks() {
    assert!(same_device("/dev/sdx1[/@]", "/dev/sdx1"));
    assert!(!same_device("/dev/sdx1", "/dev/sdx2"));

    let root = std::env::temp_dir().join(format!("phyle-device-link-{}", paths::nonce(10)));
    std::fs::create_dir_all(&root).expect("create root");
    let target = root.join("target");
    let link = root.join("link");
    std::fs::write(&target, b"").expect("write target");
    std::os::unix::fs::symlink(&target, &link).expect("create link");

    assert!(same_device(
        &link.to_string_lossy(),
        &target.to_string_lossy()
    ));
    assert_eq!(
        canonical_device(&link.to_string_lossy()),
        std::fs::canonicalize(&target)
            .expect("canonical target")
            .to_string_lossy()
    );
    assert_eq!(
        canonical_device("/dev/phyle-test-missing0"),
        "/dev/phyle-test-missing0"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn mount_source_suffixes_in_brackets_are_stripped() {
    assert_eq!(without_subvolume("/dev/sdb1[/@home]"), "/dev/sdb1");
    assert_eq!(without_subvolume("/dev/sdb1"), "/dev/sdb1");
    assert_eq!(without_subvolume("server:/export"), "server:/export");
    assert_eq!(without_subvolume("a[b[c]]"), "a");
    assert_eq!(without_subvolume("[/x]"), "");
}

#[test]
fn pseudo_filesystems_are_recognised_by_exact_type() {
    let mount = |fs_type: &str| Mount {
        point: "/x".to_string(),
        fs_type: fs_type.to_string(),
        source: None,
    };

    for fs_type in [
        "autofs",
        "bpf",
        "cgroup",
        "cgroup2",
        "configfs",
        "debugfs",
        "devpts",
        "devtmpfs",
        "efivarfs",
        "fusectl",
        "mqueue",
        "overlay",
        "proc",
        "pstore",
        "securityfs",
        "squashfs",
        "sysfs",
        "tmpfs",
        "tracefs",
    ] {
        assert!(mount(fs_type).is_pseudo(), "{fs_type}");
    }

    for fs_type in [
        "ext4",
        "btrfs",
        "vfat",
        "nfs",
        "fuse.sshfs",
        "fuse.portal",
        "ramfs",
        "Tmpfs",
        "",
    ] {
        assert!(!mount(fs_type).is_pseudo(), "{fs_type}");
    }
}

#[test]
fn user_visible_mounts_live_under_run_media_media_or_mnt() {
    for path in [
        "/run/media/user/USB",
        "/run/media/user/USB/inner",
        "/media/USB",
        "/media/user/USB",
        "/mnt/backup",
        "/mnt/a/b",
        "run/media/user/USB",
        "mnt/relative",
    ] {
        assert!(is_user_visible(Path::new(path)), "{path}");
    }

    for path in [
        "/run/media/user",
        "/run/media",
        "/media",
        "/mnt",
        "/",
        "/home/user",
        "/run/user/1000/doc",
        "/MNT/backup",
        "/srv/mnt/backup",
    ] {
        assert!(!is_user_visible(Path::new(path)), "{path}");
    }
}

#[test]
fn mountinfo_octal_escapes_decode_to_bytes() {
    assert_eq!(decode("/mnt/USB\\040One"), "/mnt/USB One");
    assert_eq!(decode("tab\\011here"), "tab\there");
    assert_eq!(decode("new\\012line"), "new\nline");
    assert_eq!(decode("back\\134slash"), "back\\slash");
    assert_eq!(decode("/mnt/end\\040"), "/mnt/end ");
    assert_eq!(decode("/mnt/caf\\303\\251"), "/mnt/caf\u{e9}");
    assert_eq!(decode("/mnt/caf\u{e9}\\040x"), "/mnt/caf\u{e9} x");
}

#[test]
fn mountinfo_escapes_that_are_short_out_of_range_or_not_octal_are_kept() {
    assert_eq!(decode("short\\04"), "short\\04");
    assert_eq!(decode("big\\400"), "big\\400");
    assert_eq!(decode("eight\\048"), "eight\\048");
    assert_eq!(decode("sign\\+12"), "sign\\+12");
    assert_eq!(decode("a\\377b"), "a\u{FFFD}b");
}

#[test]
fn octal_escapes_decode_space_tab_newline_and_backslash() {
    assert_eq!(decode(r"a\040b\011c\012d\134e"), "a b\tc\nd\\e");
    assert_eq!(decode(r"/mnt/end\040"), "/mnt/end ");
    assert_eq!(decode("plain/caf\u{e9}"), "plain/caf\u{e9}");
}

#[test]
fn octal_escapes_that_are_short_out_of_range_or_not_octal_are_kept() {
    assert_eq!(decode(r"short\04"), r"short\04");
    assert_eq!(decode(r"big\400"), r"big\400");
    assert_eq!(decode(r"eight\048"), r"eight\048");
}

#[test]
fn an_octal_escape_with_a_plus_sign_is_kept() {
    assert_eq!(decode(r"sign\+12x"), r"sign\+12x");
}

#[test]
fn octal_escapes_of_utf8_bytes_decode_to_the_character_they_spell() {
    assert_eq!(decode(r"caf\303\251"), "caf\u{e9}");
}

#[test]
fn non_ascii_text_next_to_an_escape_is_kept_whole() {
    assert_eq!(decode("caf\u{e9}\\040x"), "caf\u{e9} x");
}

#[test]
fn a_backslash_before_a_multibyte_character_is_kept() {
    assert_eq!(decode("\\12\u{e9}"), "\\12\u{e9}");
}
