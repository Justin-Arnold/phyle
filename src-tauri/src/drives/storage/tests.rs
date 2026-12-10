//! Tests for placing a path on its storage medium.

use super::*;

fn temp_root(label: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "phyle-storage-{label}-{}-{}",
        std::process::id(),
        crate::paths::nonce(10)
    ));
    std::fs::create_dir_all(&root).expect("create temp root");
    root
}

#[test]
fn remote_paths_classify_as_remote() {
    assert_eq!(Medium::of("remote://volume/dir"), Medium::Remote);
}

#[test]
fn a_remote_path_that_names_no_remote_is_not_read_as_a_local_path() {
    assert_eq!(Medium::of("remote://"), Medium::Unknown);
    assert_eq!(Medium::of("remote:///dir"), Medium::Unknown);
}

#[test]
fn concurrency_defaults_are_sane() {
    assert_eq!(Medium::Spinning.usual_workers(), 1);
    assert!(Medium::Flash.usual_workers() > 1);
    assert!(Medium::Remote.usual_workers() >= Medium::Flash.usual_workers());
    assert!(Medium::Unknown.usual_workers() >= 1);
}

#[test]
fn each_storage_class_has_a_fixed_default_concurrency() {
    assert_eq!(Medium::Spinning.usual_workers(), 1);
    assert_eq!(Medium::Flash.usual_workers(), 4);
    assert_eq!(Medium::Remote.usual_workers(), 8);
    assert_eq!(Medium::Unknown.usual_workers(), 2);
}

#[test]
fn a_concurrency_override_only_lowers_the_default_and_never_below_one() {
    assert_eq!(Medium::Flash.workers(None), 4);
    assert_eq!(Medium::Flash.workers(Some(2)), 2);
    assert_eq!(Medium::Flash.workers(Some(0)), 1);
    assert_eq!(Medium::Remote.workers(Some(100)), 8);
    assert_eq!(Medium::Spinning.workers(Some(4)), 1);
    assert_eq!(Medium::Unknown.workers(Some(1)), 1);
}

#[test]
fn non_block_sources_are_unclassified() {
    assert_eq!(is_rotational("tmpfs"), None);
    assert_eq!(is_rotational("nfs.example:/export"), None);
    assert_eq!(is_rotational("overlay"), None);
}

#[test]
fn a_missing_block_device_is_unclassified() {
    assert_eq!(is_rotational("/dev/phyle-test-missing0"), None);
}

#[test]
fn rotational_flags_read_zero_as_solid_and_one_as_rotational() {
    let root = temp_root("rotational");
    let file = root.join("rotational");

    for (contents, expected) in [
        ("0\n", Some(false)),
        ("1\n", Some(true)),
        (" 1 ", Some(true)),
        ("2\n", None),
        ("", None),
    ] {
        std::fs::write(&file, contents).expect("write flag");
        assert_eq!(rotational_flag(&file), expected, "{contents:?}");
    }
    assert_eq!(rotational_flag(&root.join("missing")), None);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_missing_path_resolves_to_its_nearest_existing_ancestor() {
    let root = temp_root("resolve");
    let canonical_root = std::fs::canonicalize(&root).expect("canonical root");
    let target = root.join("target");
    let link = root.join("link");
    std::fs::create_dir_all(&target).expect("create target");
    std::os::unix::fs::symlink(&target, &link).expect("create link");

    assert_eq!(
        nearest_existing(&root.join("not/yet/created.txt")),
        canonical_root
    );
    assert_eq!(nearest_existing(&root), canonical_root);
    assert_eq!(
        nearest_existing(&link.join("new.txt")),
        canonical_root.join("target")
    );
    assert_eq!(
        nearest_existing(Path::new("phyle-no-such-dir/child")),
        PathBuf::from("phyle-no-such-dir/child")
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// A sysfs tree under `root`: `class/block/<name>` links to
/// `devices/<path>`, as the kernel lays it out.
fn sys_device(root: &Path, name: &str, path: &str) -> PathBuf {
    let device = root.join("devices").join(path);
    std::fs::create_dir_all(&device).expect("make device");
    let class = root.join("class/block");
    std::fs::create_dir_all(&class).expect("make class folder");
    std::os::unix::fs::symlink(&device, class.join(name)).expect("link the device");
    device
}

#[test]
fn a_partition_is_placed_on_its_disk() {
    let sys = temp_root("sys-partition");
    sys_device(&sys, "sda", "block/sda");
    let partition = sys_device(&sys, "sda1", "block/sda/sda1");
    std::fs::write(partition.join("partition"), "1").expect("mark partition");

    assert_eq!(whole_disks(&sys, "sda1"), vec!["sda".to_string()]);
    assert_eq!(whole_disks(&sys, "sda"), vec!["sda".to_string()]);
}

#[test]
fn luks_on_lvm_on_two_disks_is_placed_on_both_disks() {
    let sys = temp_root("sys-dm");
    for (name, path) in [("nvme0n1", "block/nvme0n1"), ("sdb", "block/sdb")] {
        sys_device(&sys, name, path);
    }
    for (name, path, disk) in [
        ("nvme0n1p2", "block/nvme0n1/nvme0n1p2", "nvme0n1"),
        ("sdb1", "block/sdb/sdb1", "sdb"),
    ] {
        let partition = sys_device(&sys, name, path);
        std::fs::write(partition.join("partition"), "2").expect("mark partition");
        let _ = disk;
    }
    let lvm = sys_device(&sys, "dm-0", "virtual/block/dm-0");
    std::fs::create_dir_all(lvm.join("slaves/nvme0n1p2")).expect("slave");
    std::fs::create_dir_all(lvm.join("slaves/sdb1")).expect("slave");
    let luks = sys_device(&sys, "dm-1", "virtual/block/dm-1");
    std::fs::create_dir_all(luks.join("slaves/dm-0")).expect("slave");

    assert_eq!(
        whole_disks(&sys, "dm-1"),
        vec!["nvme0n1".to_string(), "sdb".to_string()]
    );
}

#[test]
fn a_device_sysfs_doesnt_know_is_its_own_disk() {
    let sys = temp_root("sys-unknown");

    assert_eq!(whole_disks(&sys, "loop0"), vec!["loop0".to_string()]);
}
