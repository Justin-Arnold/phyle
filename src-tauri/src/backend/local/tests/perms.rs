use std::fs;
use std::os::unix::fs::MetadataExt;

use super::set_mode;
use crate::backend::local::owner;
use crate::backend::local::{perms_from_mode, perms_of, Mode};
use crate::backend::scratch::Scratch;

#[test]
fn local_symbolic_modes_show_the_nine_permission_bits_only() {
    assert_eq!(Mode(0o755).symbolic(), "rwxr-xr-x");
    assert_eq!(Mode(0o640).symbolic(), "rw-r-----");
    assert_eq!(Mode(0o000).symbolic(), "---------");
    assert_eq!(Mode(0o777).symbolic(), "rwxrwxrwx");
    assert_eq!(Mode(0o4755).symbolic(), "rwxr-xr-x");
    assert_eq!(Mode(0o1777).symbolic(), "rwxrwxrwx");
    assert_eq!(Mode(0o007).symbolic(), "------rwx");
}

#[test]
fn symbolic_modes_show_the_nine_permission_bits_only() {
    assert_eq!(Mode(0o755).symbolic(), "rwxr-xr-x");
    assert_eq!(Mode(0o644).symbolic(), "rw-r--r--");
    assert_eq!(Mode(0o000).symbolic(), "---------");
    assert_eq!(Mode(0o777).symbolic(), "rwxrwxrwx");
    assert_eq!(Mode(0o4755).symbolic(), "rwxr-xr-x");
    assert_eq!(Mode(0o1777).symbolic(), "rwxrwxrwx");
    assert_eq!(Mode(0o070).symbolic(), "---rwx---");
}

#[test]
fn a_class_reads_its_three_bits() {
    let owner = Mode(0o640).class(6);
    assert!(owner.read && owner.write && !owner.execute);

    let group = Mode(0o640).class(3);
    assert!(group.read && !group.write && !group.execute);

    let others = Mode(0o641).class(0);
    assert!(!others.read && !others.write && others.execute);
}

#[test]
fn metadata_permissions_keep_special_bits_in_mode_but_not_in_octal() {
    let root = Scratch::new("sticky");
    let folder = root.join("shared");
    fs::create_dir_all(&folder).expect("create folder");
    set_mode(&folder, 0o1755);
    let metadata = fs::metadata(&folder).expect("folder metadata");

    let permissions = perms_of(&metadata).expect("always some");

    assert_eq!(permissions.mode, 0o1755);
    assert_eq!(permissions.octal, "755");
    assert_eq!(permissions.symbolic, "rwxr-xr-x");
    assert!(permissions.others.execute);
    assert_eq!(permissions.uid, Some(metadata.uid()));
    assert_eq!(permissions.gid, Some(metadata.gid()));
    assert_eq!(permissions.owner_name, owner::user(metadata.uid()));

    set_mode(&folder, 0o755);
}

#[test]
fn permissions_for_a_mode_keep_special_bits_in_mode_but_not_in_octal() {
    let permissions = Mode(0o4755).perms(Some(0), None, Some("root".to_string()), None);

    assert_eq!(permissions.mode, 0o4755);
    assert_eq!(permissions.octal, "755");
    assert_eq!(permissions.symbolic, "rwxr-xr-x");
    assert!(permissions.owner.write);
    assert!(!permissions.group.write);
    assert!(permissions.others.execute);
    assert_eq!(permissions.owner_name.as_deref(), Some("root"));
    assert_eq!(permissions.group_name, None);
    assert_eq!(permissions.uid, Some(0));
    assert_eq!(permissions.gid, None);

    assert_eq!(Mode(0o7).perms(None, None, None, None).octal, "007");
}

#[test]
fn unix_mode_permissions_skip_name_lookups_when_asked() {
    let permissions = perms_from_mode(0o600, Some(0), Some(0), false);
    assert_eq!(permissions.owner_name, None);
    assert_eq!(permissions.group_name, None);
    assert_eq!(permissions.uid, Some(0));
    assert_eq!(permissions.gid, Some(0));
    assert_eq!(permissions.octal, "600");

    let unknown = perms_from_mode(0o7, None, None, true);
    assert_eq!(unknown.owner_name, None);
    assert_eq!(unknown.group_name, None);
    assert_eq!(unknown.octal, "007");
}

#[test]
fn a_mode_is_read_only_only_when_no_one_can_write() {
    assert!(Mode(0o444).read_only());
    assert!(Mode(0o555).read_only());
    assert!(Mode(0o4555).read_only());
    assert!(Mode(0).read_only());
    assert!(!Mode(0o644).read_only());
    assert!(!Mode(0o200).read_only());
    assert!(!Mode(0o020).read_only());
    assert!(
        !Mode(0o442).read_only(),
        "a mode where only others can write is not read-only"
    );
}

#[test]
fn search_follows_each_read_bit() {
    assert_eq!(Mode(0o644).searchable(), 0o755);
    assert_eq!(Mode(0o600).searchable(), 0o700);
    assert_eq!(Mode(0o640).searchable(), 0o750);
    assert_eq!(Mode(0o604).searchable(), 0o705);
    assert_eq!(Mode(0o200).searchable(), 0o200);
    assert_eq!(Mode(0o000).searchable(), 0o000);
    assert_eq!(Mode(0o4644).searchable(), 0o4755);
    assert_eq!(Mode(0o060).searchable(), 0o070);
}

#[test]
fn a_file_below_takes_execute_only_when_it_had_some_and_never_special_bits() {
    assert_eq!(Mode(0o755).for_file(false), 0o644);
    assert_eq!(Mode(0o755).for_file(true), 0o755);
    assert_eq!(Mode(0o2775).for_file(false), 0o664);
    assert_eq!(Mode(0o2775).for_file(true), 0o775);
    assert_eq!(Mode(0o4755).for_file(true), 0o755);
    assert_eq!(Mode(0o1777).for_file(false), 0o666);
    assert_eq!(Mode(0o644).for_file(true), 0o644);
}

#[test]
fn recursive_chmod_gives_folders_search_wherever_read_is_set() {
    assert_eq!(Mode(0o644).searchable(), 0o755);
    assert_eq!(Mode(0o600).searchable(), 0o700);
    assert_eq!(Mode(0o640).searchable(), 0o750);
    assert_eq!(Mode(0o604).searchable(), 0o705);
    assert_eq!(Mode(0o444).searchable(), 0o555);
    assert_eq!(Mode(0o200).searchable(), 0o200);
    assert_eq!(Mode(0o000).searchable(), 0o000);
    assert_eq!(Mode(0o755).searchable(), 0o755);
    assert_eq!(Mode(0o4644).searchable(), 0o4755);
    assert_eq!(
        Mode(0o060).searchable(),
        0o070,
        "group read adds group search even when the owner has none"
    );
}
