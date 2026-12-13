//! Tests for turning mounts into drives, and their order.

use super::*;
use crate::paths;

fn drive(name: &str, path: &str) -> Drive {
    Drive {
        name: name.to_string(),
        path: path.to_string(),
        device_path: None,
        detail: None,
        is_removable: true,
        is_mounted: true,
        is_encrypted: false,
        needs_unlock: false,
        capabilities: None,
        health: None,
    }
}

fn mounted_line(line: &str) -> Option<Drive> {
    Mount::parse(line).and_then(|mount| mounted(&mount))
}

#[test]
fn mountinfo_lines_for_pseudo_filesystems_are_not_volumes() {
    assert!(mounted_line("22 28 0:21 / /proc rw,nosuid - proc proc rw").is_none());
    assert!(mounted_line("60 28 0:40 / /run/media/user/RAM rw - tmpfs tmpfs rw").is_none());
}

#[test]
fn mountinfo_lines_without_a_separator_or_enough_fields_are_not_volumes() {
    assert!(mounted_line("").is_none());
    assert!(mounted_line("36 25 8:17 / /mnt/usb rw ext4 /dev/sdx1 rw").is_none());
    assert!(mounted_line("36 25 - ext4").is_none());
}

#[test]
fn a_user_visible_mount_point_that_is_not_a_folder_is_not_a_volume() {
    assert!(mounted_line(
        "36 25 8:17 / /mnt/phyle-test-missing-mount rw,relatime - ext4 /dev/sdx1 rw"
    )
    .is_none());
}

#[test]
fn a_hidden_mount_point_of_a_non_removable_source_is_not_a_volume() {
    let root = std::env::temp_dir().join(format!("phyle-volume-{}", paths::nonce(10)));
    std::fs::create_dir_all(&root).expect("create mount point folder");
    let mount_point = root.to_string_lossy().into_owned();

    assert!(mounted_line(&format!(
        "36 25 8:17 / {mount_point} rw - ext4 /dev/phyle-test-missing0 rw"
    ))
    .is_none());
    assert!(mounted_line(&format!(
        "36 25 0:50 / {mount_point} rw - fuse.sshfs host:/export rw"
    ))
    .is_none());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn volumes_sort_by_name_ignoring_case_then_by_path() {
    let mut drives = vec![
        drive("beta", "/1"),
        drive("Alpha", "/z"),
        drive("Gamma", "/g"),
        drive("alpha", "/a"),
    ];

    sort(&mut drives);

    assert_eq!(
        drives
            .iter()
            .map(|drive| (drive.name.as_str(), drive.path.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("alpha", "/a"),
            ("Alpha", "/z"),
            ("beta", "/1"),
            ("Gamma", "/g"),
        ]
    );
}
