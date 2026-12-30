use std::fs;
use std::os::unix::fs::MetadataExt;

use super::set_mode;
use crate::backend::local::owner;
use crate::backend::local::read::{entry_at, seconds};
use crate::backend::scratch::Scratch;
use crate::backend::{Backend, LocalFs};
use crate::error::ErrorKind;
use crate::model::EntryKind;
use crate::paths;

#[test]
fn an_unreadable_entry_still_lists_with_its_error() {
    let root = Scratch::new("unreadable-entries");
    let folder = root.join("no-search");
    fs::create_dir_all(folder.join("child-dir")).expect("create child dir");
    fs::write(folder.join("child.txt"), "x").expect("write child file");
    // Readable but not searchable: the names list, but no entry can be stat'ed,
    // the same way a dead mount inside a folder fails.
    set_mode(&folder, 0o444);

    let result = LocalFs.list(&Scratch::text(&folder));
    set_mode(&folder, 0o755);

    let entries = result.expect("the folder still lists");
    assert_eq!(entries.len(), 2);

    // root can stat anything, so the errors only show for a normal user.
    if unsafe { libc::geteuid() } != 0 {
        assert!(entries.iter().all(|entry| entry.error.is_some()));
        let directory = entries
            .iter()
            .find(|entry| entry.name == "child-dir")
            .expect("child dir listed");
        assert_eq!(directory.kind, EntryKind::Directory);
    }
}

#[test]
fn details_of_a_file_report_its_size_times_and_permissions() {
    let root = Scratch::new("stat-file");
    let file = root.join("notes.txt");
    fs::write(&file, "hello").expect("write file");
    set_mode(&file, 0o640);
    let metadata = fs::metadata(&file).expect("file metadata");

    let details = LocalFs
        .details(&Scratch::text(&file))
        .expect("details of file");

    assert_eq!(details.path, Scratch::text(&file));
    assert_eq!(details.kind, EntryKind::File);
    assert_eq!(details.size, Some(5));
    assert_eq!(details.modified_at, seconds(metadata.modified()));
    assert_eq!(details.accessed_at, seconds(metadata.accessed()));
    assert_eq!(details.created_at, seconds(metadata.created()));
    assert!(!details.is_hidden);
    assert!(!details.is_symlink);
    assert!(!details.is_readonly);

    let permissions = details.permissions.expect("local details have permissions");
    assert_eq!(permissions.mode, 0o640);
    assert_eq!(permissions.octal, "640");
    assert_eq!(permissions.symbolic, "rw-r-----");
    assert!(permissions.owner.read && permissions.owner.write && !permissions.owner.execute);
    assert!(permissions.group.read && !permissions.group.write);
    assert!(!permissions.others.read);
    assert_eq!(permissions.uid, Some(metadata.uid()));
    assert_eq!(permissions.gid, Some(metadata.gid()));
    assert_eq!(permissions.owner_name, owner::user(metadata.uid()));
    assert_eq!(permissions.group_name, owner::group(metadata.gid()));
}

#[test]
fn details_of_a_folder_have_no_size() {
    let root = Scratch::new("stat-folder");

    let details = LocalFs
        .details(&Scratch::text(&root))
        .expect("details of folder");

    assert_eq!(details.kind, EntryKind::Directory);
    assert_eq!(details.size, None);
    assert!(!details.is_symlink);
}

#[test]
fn details_of_a_symlink_describe_its_target_but_keep_the_link_path() {
    let root = Scratch::new("stat-symlink");
    let target = root.join("target.bin");
    let link = root.join("link");
    fs::write(&target, "123456789").expect("write target");
    set_mode(&target, 0o600);
    std::os::unix::fs::symlink(&target, &link).expect("create link");

    let details = LocalFs
        .details(&Scratch::text(&link))
        .expect("details of link");

    assert_eq!(details.path, Scratch::text(&link));
    assert_eq!(details.kind, EntryKind::File);
    assert_eq!(details.size, Some(9));
    assert!(details.is_symlink);
    assert_eq!(details.permissions.expect("permissions").octal, "600");
}

#[test]
fn details_of_a_dangling_symlink_describe_the_link_itself() {
    let root = Scratch::new("stat-dangling");
    let link = root.join("dangling");
    std::os::unix::fs::symlink(root.join("missing"), &link).expect("create link");

    let details = LocalFs
        .details(&Scratch::text(&link))
        .expect("details of dangling link");

    assert_eq!(details.kind, EntryKind::Symlink);
    assert_eq!(details.size, None);
    assert!(details.is_symlink);
    assert!(!details.is_readonly);
    assert_eq!(details.permissions.expect("permissions").mode, 0o777);
}

#[test]
fn details_of_a_missing_path_are_an_io_error_naming_the_path() {
    let root = Scratch::new("stat-missing");
    let missing = root.join("missing");

    let error = LocalFs
        .details(&Scratch::text(&missing))
        .expect_err("missing path");

    assert_eq!(error.kind, ErrorKind::Io);
    assert!(error.message.starts_with("Unable to read file metadata: "));
    assert_eq!(error.path, Some(Scratch::text(&missing)));
}

#[test]
fn details_expand_a_tilde_to_the_home_folder() {
    let home = paths::home().expect("home folder");

    let details = LocalFs.details(" ~ ").expect("details of home");

    assert_eq!(details.path, Scratch::text(&home));
}

#[test]
fn an_entry_for_a_symlink_takes_its_target_kind() {
    let root = Scratch::new("entry-symlink");
    let folder = root.join("folder");
    let file = root.join("file.txt");
    let folder_link = root.join("folder-link");
    let file_link = root.join("file-link");
    let dangling = root.join("dangling");
    fs::create_dir_all(&folder).expect("create folder");
    fs::write(&file, "four").expect("write file");
    std::os::unix::fs::symlink(&folder, &folder_link).expect("folder link");
    std::os::unix::fs::symlink(&file, &file_link).expect("file link");
    std::os::unix::fs::symlink(root.join("missing"), &dangling).expect("dangling link");

    let to_folder = entry_at(folder_link.to_str().unwrap()).expect("folder link");
    assert_eq!(to_folder.name, "folder-link");
    assert_eq!(to_folder.path, Scratch::text(&folder_link));
    assert_eq!(to_folder.kind, EntryKind::Directory);
    assert_eq!(to_folder.size, None);
    assert!(to_folder.is_symlink);

    let to_file = entry_at(file_link.to_str().unwrap()).expect("file link");
    assert_eq!(to_file.kind, EntryKind::File);
    assert_eq!(to_file.size, Some(4));
    assert!(to_file.is_symlink);

    let broken = entry_at(dangling.to_str().unwrap()).expect("dangling link");
    assert_eq!(broken.kind, EntryKind::Symlink);
    assert_eq!(broken.size, None);
    assert!(broken.is_symlink);
    assert!(!broken.is_readonly);
    assert_eq!(broken.tag_color, None);
    assert_eq!(broken.error, None);
}

#[test]
fn an_entry_for_a_dot_file_is_hidden() {
    let root = Scratch::new("entry-hidden");
    let hidden = root.join(".secret");
    let visible = root.join("plain.txt");
    fs::write(&hidden, "x").expect("write hidden");
    fs::write(&visible, "x").expect("write visible");

    let hidden_entry = entry_at(hidden.to_str().unwrap()).expect("hidden");
    assert_eq!(hidden_entry.name, ".secret");
    assert!(hidden_entry.is_hidden);
    assert!(
        !entry_at(visible.to_str().unwrap())
            .expect("visible")
            .is_hidden
    );
}

#[test]
fn an_entry_is_read_only_only_when_no_write_bit_is_set() {
    let root = Scratch::new("entry-readonly");
    let locked = root.join("locked.txt");
    let owner_only = root.join("owner-only.txt");
    let others_only = root.join("others-only.txt");
    for path in [&locked, &owner_only, &others_only] {
        fs::write(path, "x").expect("write file");
    }
    set_mode(&locked, 0o444);
    set_mode(&owner_only, 0o200);
    set_mode(&others_only, 0o442);

    assert!(
        entry_at(locked.to_str().unwrap())
            .expect("locked")
            .is_readonly
    );
    assert!(
        !entry_at(owner_only.to_str().unwrap())
            .expect("owner only")
            .is_readonly
    );
    assert!(
        !entry_at(others_only.to_str().unwrap())
            .expect("others only")
            .is_readonly
    );
}

#[test]
fn a_listing_puts_folders_first_then_sorts_names_ignoring_case() {
    let root = Scratch::new("list-order");
    fs::create_dir_all(root.join("Zoo")).expect("create Zoo");
    fs::create_dir_all(root.join("apple")).expect("create apple");
    for name in ["b", "B", "a"] {
        fs::write(root.join(name), "x").expect("write file");
    }
    std::os::unix::fs::symlink(root.join("missing"), root.join("0-dangling"))
        .expect("dangling link");

    let names = LocalFs
        .list(&Scratch::text(&root))
        .expect("list")
        .into_iter()
        .map(|entry| entry.name)
        .collect::<Vec<_>>();

    assert_eq!(names, vec!["apple", "Zoo", "a", "B", "b", "0-dangling"]);
}

#[test]
fn a_folder_is_read_a_batch_at_a_time_until_told_to_stop() {
    let root = Scratch::new("read-in-batches");
    for number in 0..600 {
        fs::write(root.join(format!("{number}.txt")), "").expect("write a file");
    }
    let path = root.to_string_lossy().into_owned();

    let mut sizes = Vec::new();
    crate::backend::local::list_each(&path, 256, |batch| {
        sizes.push(batch.len());
        true
    })
    .expect("read the folder");
    assert_eq!(sizes, [256, 256, 88]);

    let mut calls = 0;
    crate::backend::local::list_each(&path, 256, |_| {
        calls += 1;
        false
    })
    .expect("a stopped read isn't an error");
    assert_eq!(calls, 1, "reading stopped after the first batch");

    let file = root.join("0.txt").to_string_lossy().into_owned();
    let error = crate::backend::local::list_each(&file, 256, |_| true).expect_err("not a folder");
    assert_eq!(error.kind, ErrorKind::NotAFolder);
}

#[test]
fn file_identity_survives_refresh_rename_and_delete_beside_non_utf8_names() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let root = Scratch::new("file-identity");
    let invalid = root.join(OsStr::from_bytes(b"report-\xff.txt"));
    let literal = root.join("report-�.txt");
    fs::write(&invalid, b"untouched").unwrap();
    fs::write(&literal, b"real").unwrap();

    let folder = Scratch::text(&root);
    let entries = LocalFs.list(&folder).unwrap();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let selected = &entries[0];
    assert_eq!(selected.path, Scratch::text(&literal));
    assert_eq!(selected.size, Some(4));
    assert_eq!(fs::read(&selected.path).unwrap(), b"real");
    assert_eq!(LocalFs.details(&selected.path).unwrap().size, Some(4));

    let renamed = Scratch::text(&root.join("renamed.txt"));
    LocalFs.rename(&selected.path, &renamed).unwrap();
    assert!(!literal.exists());
    assert_eq!(fs::read(&invalid).unwrap(), b"untouched");
    let refreshed = LocalFs.list(&folder).unwrap();
    assert_eq!(refreshed.len(), 1);
    assert_eq!(refreshed[0].path, renamed);
    assert_eq!(fs::read(&renamed).unwrap(), b"real");
    LocalFs.delete(&refreshed[0].path).unwrap();
    assert!(!std::path::Path::new(&renamed).exists());
    assert_eq!(fs::read(&invalid).unwrap(), b"untouched");
    let error = LocalFs.list(&folder).expect_err("the folder is not empty");
    assert_eq!(error.kind, ErrorKind::InvalidPath);
    assert!(error.message.contains("UTF-8"));
}
