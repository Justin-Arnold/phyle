//! Tests of the SMB provider against a Samba server run for the tests (see
//! [`server`]). Most share one server and keep to a folder of their own on
//! it; those that count or drop connections start their own.

pub mod server;

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures::{StreamExt, TryStreamExt};

use super::Smb;
use crate::error::{ErrorKind, Result};
use crate::jobs::{JobCtx, Jobs};
use crate::model::{Entry, EntryKind};
use crate::provider::stage;
use crate::provider::tests::{
    reads_walks_and_lookups, renames_only_onto_free_names, run, single_operations,
};
use crate::provider::{Provider, Role};
use crate::remote::RemoteConfig;
use server::{Server, HIDDEN, PASSWORD, SHARES, USER};

/// The server every test without needs of its own uses, or a return from
/// the test when Samba isn't there to run.
macro_rules! shared_server {
    () => {
        match Server::shared() {
            Some(server) => server,
            None => return,
        }
    };
}

/// A server of the test's own.
macro_rules! own_server {
    () => {
        match Server::start() {
            Some(server) => server,
            None => return,
        }
    };
}

fn config(server: &Server, path: &str, root: Option<&str>, login: &[(&str, &str)]) -> RemoteConfig {
    let mut options: HashMap<String, String> = login
        .iter()
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect();
    options.insert(
        "endpoint".to_string(),
        format!("smb://{}/{path}", server.address()),
    );
    RemoteConfig {
        id: "nas".to_string(),
        name: "NAS".to_string(),
        scheme: "smb".to_string(),
        root: root.map(str::to_string),
        options,
    }
}

const LOGIN: [(&str, &str); 2] = [("username", USER), ("password", PASSWORD)];

fn open(server: &Server, path: &str, root: Option<&str>) -> Result<Smb> {
    run(Smb::open(&config(server, path, root, &LOGIN)))
}

/// The share `one` rooted at a new folder of the test's own, and that
/// folder's name.
fn open_folder(server: &Server, label: &str) -> (Smb, String) {
    let folder = server.folder("one", label);
    let smb = open(server, "one", Some(&folder)).expect("connect");
    (smb, folder)
}

fn list(provider: &Smb, inner: &str) -> Vec<Entry> {
    let mut entries: Vec<_> =
        run(async { provider.list(inner).await.expect("list").try_concat().await })
            .expect("read the listing");
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

fn names(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|entry| entry.name.as_str()).collect()
}

/// Waits up to five seconds for `done`.
fn eventually(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..100 {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

#[test]
fn smb_does_the_single_operations() {
    let server = shared_server!();
    let (smb, folder) = open_folder(server, "single");

    single_operations(&smb, &server.share("one").join(folder), str::to_string);
}

#[test]
fn smb_renames_only_onto_free_names() {
    let server = shared_server!();
    let (smb, folder) = open_folder(server, "exclusive");

    renames_only_onto_free_names(&smb, &server.share("one").join(folder), str::to_string);
}

#[test]
fn smb_reads_ranges_walks_and_tells_absent_from_failed() {
    let server = shared_server!();
    let (smb, folder) = open_folder(server, "reads");

    reads_walks_and_lookups(&smb, &server.share("one").join(folder));
}

#[test]
fn a_server_alone_lists_its_shares_as_folders_and_refuses_to_change_them() {
    let server = shared_server!();
    let folder = server.folder("one", "server");
    fs::write(server.share("one").join(&folder).join("a.txt"), b"a").unwrap();
    fs::write(server.share(HIDDEN).join("secret.txt"), b"s").unwrap();
    let smb = open(server, "", None).expect("connect to the server");

    let top = list(&smb, "");
    assert_eq!(
        names(&top),
        SHARES,
        "the hidden share and IPC$ aren't listed"
    );
    assert!(top.iter().all(|entry| entry.kind == EntryKind::Directory));
    assert_eq!(top[0].path, "remote://nas/one");
    assert!(run(smb.stat("")).unwrap().is_dir());
    assert!(run(smb.stat("one")).unwrap().is_dir());

    let inside = list(&smb, &format!("one/{folder}"));
    assert_eq!(names(&inside), ["a.txt"]);
    assert_eq!(inside[0].path, format!("remote://nas/one/{folder}/a.txt"));
    assert_eq!(
        names(&list(&smb, HIDDEN)),
        ["secret.txt"],
        "a hidden share opens by its path"
    );

    assert_eq!(run(smb.lookup("nope")).unwrap(), None);
    assert_eq!(run(smb.lookup("one/nope")).unwrap(), None);
    let missing = run(smb.stat("nope/a")).unwrap_err();
    assert_eq!(missing.kind, ErrorKind::RemoteStatFailed);

    for refused in [
        run(smb.create_folder("new")),
        run(smb.create_file("new.txt")),
        run(smb.delete("one")),
        run(smb.rename("one", "uno")),
        run(smb.open_write("new.txt", false)).map(|_| ()),
    ] {
        let error = refused.unwrap_err();
        assert_eq!(error.kind, ErrorKind::Unsupported);
        assert!(error.message.contains("shares"), "{}", error.message);
    }
    assert!(server.share("one").join(&folder).join("a.txt").exists());
}

#[test]
fn a_big_folder_arrives_in_batches_and_a_stopped_listing_closes_its_folder() {
    let server = own_server!();
    let folder = server.folder("one", "big");
    for index in 0..2000 {
        fs::write(
            server
                .share("one")
                .join(&folder)
                .join(format!("file-with-a-longer-name-{index:04}")),
            b"x",
        )
        .unwrap();
    }
    let smb = open(&server, "one", Some(&folder)).unwrap();

    let batches: Vec<_> =
        run(async { smb.list("").await.unwrap().try_collect::<Vec<_>>().await }).unwrap();
    assert!(batches.len() >= 2, "{} batches", batches.len());
    assert_eq!(batches.iter().map(Vec::len).sum::<usize>(), 2000);
    assert!(eventually(|| server.open_files() == 0));

    run(async {
        let mut listing = smb.list("").await.unwrap();
        listing.next().await.unwrap().unwrap();
        assert_eq!(
            server.open_files(),
            1,
            "the folder is open while it's listed"
        );
    });
    assert!(
        eventually(|| server.open_files() == 0),
        "the stopped listing's folder was closed"
    );
}

#[test]
fn reads_follow_on_and_jump() {
    let server = own_server!();
    let folder = server.folder("one", "reads");
    let content: Vec<u8> = (0..5_000_000u32).map(|index| (index % 251) as u8).collect();
    fs::write(server.share("one").join(&folder).join("big.bin"), &content).unwrap();
    let smb = open(&server, "one", Some(&folder)).unwrap();

    let reader = run(smb.open_read("big.bin")).unwrap();
    let mut read = Vec::new();
    let mut offset = 0;
    while offset < content.len() as u64 {
        let end = (offset + 256 * 1024).min(content.len() as u64);
        read.extend_from_slice(&run(reader.read(offset..end)).unwrap());
        offset = end;
    }
    assert!(read == content, "a file read in order comes back whole");

    assert_eq!(
        &run(reader.read(1000..1010)).unwrap()[..],
        &content[1000..1010],
        "a jump back reads from there"
    );
    assert_eq!(
        run(reader.read(4_999_990..5_000_100)).unwrap().len(),
        10,
        "a read past the end is short"
    );
    assert!(run(reader.read(5_000_000..5_000_010)).unwrap().is_empty());

    drop(reader);
    assert!(
        eventually(|| server.open_files() == 0),
        "the file was closed"
    );
}

#[test]
fn writes_go_in_order_and_refuse_to_replace_when_asked() {
    let server = shared_server!();
    let (smb, folder) = open_folder(server, "writes");
    let content: Vec<u8> = (0..3_000_000u32).map(|index| (index % 253) as u8).collect();

    run(async {
        let mut writer = smb.open_write("new.bin", true).await.unwrap();
        for piece in content.chunks(300_000) {
            writer.write(Bytes::copy_from_slice(piece)).await.unwrap();
        }
        assert_eq!(writer.close().await.unwrap(), content.len() as u64);
    });
    assert!(fs::read(server.share("one").join(&folder).join("new.bin")).unwrap() == content);

    let refused = run(smb.open_write("new.bin", true))
        .err()
        .expect("it's there");
    assert_eq!(refused.kind, ErrorKind::Exists);

    run(async {
        let mut writer = smb.open_write("new.bin", false).await.unwrap();
        writer.write(Bytes::from_static(b"short")).await.unwrap();
        writer.close().await.unwrap();
    });
    assert_eq!(
        fs::read(server.share("one").join(&folder).join("new.bin")).unwrap(),
        b"short",
        "a write that may replace does"
    );
}

#[test]
fn a_staged_write_replaces_a_file_and_leaves_nothing_behind() {
    let server = shared_server!();
    let (smb, folder) = open_folder(server, "stage");
    let real = server.share("one").join(&folder);
    fs::write(real.join("f.txt"), b"old").unwrap();

    run(async {
        let mut staged = stage::open(&smb, "f.txt", true, None).await.unwrap();
        staged
            .write(&smb, Bytes::from_static(b"new contents"))
            .await
            .unwrap();
        staged.finish(&smb, 12, &mut |_| Ok(())).await.unwrap();
    });

    assert_eq!(fs::read(real.join("f.txt")).unwrap(), b"new contents");
    assert_eq!(
        fs::read_dir(&real).unwrap().count(),
        1,
        "no stage file is left"
    );
}

#[test]
fn files_copy_on_the_server_and_renames_stay_in_one_share() {
    let server = shared_server!();
    let one = server.folder("one", "copy");
    let two = server.folder("two", "copy");
    fs::write(server.share("one").join(&one).join("a.txt"), b"abc").unwrap();
    let smb = open(server, "", None).unwrap();
    let a = format!("one/{one}/a.txt");
    let b = format!("one/{one}/b.txt");

    run(smb.copy_here(&a, &b, true)).expect("copy on the server");
    assert_eq!(
        fs::read(server.share("one").join(&one).join("b.txt")).unwrap(),
        b"abc"
    );
    let occupied = run(smb.copy_here(&a, &b, true)).unwrap_err();
    assert_eq!(occupied.kind, ErrorKind::Exists);

    let across = format!("two/{two}/a.txt");
    assert_eq!(
        run(smb.copy_here(&a, &across, true)).unwrap_err().kind,
        ErrorKind::Unsupported,
        "the engine streams a copy between shares"
    );
    assert_eq!(
        run(smb.rename(&a, &across)).unwrap_err().kind,
        ErrorKind::Unsupported,
        "the engine moves between shares by a copy"
    );

    run(smb.rename(&b, &a)).expect("a rename replaces a file");
    assert_eq!(names(&list(&smb, &format!("one/{one}"))), ["a.txt"]);
}

#[test]
fn a_deleted_file_disappears_from_the_next_listing_even_with_a_reader_open() {
    let server = shared_server!();
    let folder = server.folder("one", "listing-after-delete");
    let real = server.share("one").join(&folder);
    fs::write(real.join("read.txt"), b"preview").unwrap();
    fs::write(real.join("keep.txt"), b"keep").unwrap();
    let browse = open(server, "", None).unwrap();
    let transfer = browse.for_role(Role::Transfer);
    let parent = format!("one/{folder}");
    let file = format!("{parent}/read.txt");
    let reader = run(browse.open_read(&file)).unwrap();

    run(transfer.delete(&file)).unwrap();
    assert_eq!(names(&list(&browse, &parent)), ["keep.txt"]);

    // The same name can be used again as soon as Samba closes the handle.
    drop(reader);
    assert!(eventually(|| !real.join("read.txt").exists()));
    fs::write(real.join("read.txt"), b"replacement").unwrap();
    assert_eq!(names(&list(&browse, &parent)), ["keep.txt", "read.txt"]);
}

#[test]
fn a_folder_and_what_is_in_it_are_deleted() {
    let server = shared_server!();
    let (smb, folder) = open_folder(server, "delete");
    let real = server.share("one").join(&folder);
    fs::create_dir_all(real.join("tree/deep/deeper")).unwrap();
    fs::write(real.join("tree/a"), b"a").unwrap();
    fs::write(real.join("tree/deep/deeper/b"), b"b").unwrap();

    run(smb.delete("tree")).expect("delete the folder");
    assert!(!real.join("tree").exists());

    let missing = run(smb.delete("tree")).unwrap_err();
    assert_eq!(missing.kind, ErrorKind::RemoteStatFailed);
}

#[test]
fn details_show_times_and_attributes_but_no_permissions() {
    let server = shared_server!();
    let (smb, folder) = open_folder(server, "details");
    fs::write(server.share("one").join(&folder).join(".dot"), b"12345").unwrap();

    let details = run(smb.details(".dot")).unwrap();
    assert_eq!(details.kind, EntryKind::File);
    assert_eq!(details.size, Some(5));
    assert!(details.is_hidden);
    assert!(details.modified_at.is_some());
    assert!(details.accessed_at.is_some());
    assert!(details.permissions.is_none());

    let refused = run(smb.chmod(".dot", 0o600, false)).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Unsupported);
}

#[test]
fn logins_are_refused_plainly_and_a_locked_keyring_never_falls_back() {
    let server = own_server!();

    let wrong = run(Smb::open(&config(
        &server,
        "one",
        None,
        &[("username", USER), ("password", "wrong")],
    )))
    .err()
    .expect("a wrong password");
    assert_eq!(wrong.kind, ErrorKind::RemoteLoginRefused);
    assert_eq!(wrong.path.as_deref(), Some("remote://nas/"));
    // The refused login's connection closes in the background.
    let start = Instant::now();
    while server.connections() > 0 && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        server.connections(),
        0,
        "the refused login's connection closed"
    );

    let locked = run(Smb::open(&config(
        &server,
        "one",
        None,
        &[("username", USER), ("password", "")],
    )))
    .err()
    .expect("no password");
    assert_eq!(locked.kind, ErrorKind::RemoteLoginRefused);
    assert!(locked.message.contains("keyring"), "{}", locked.message);
    assert_eq!(server.connections(), 0, "nothing was tried");

    let anonymous = run(Smb::open(&config(&server, "public", None, &[]))).expect("anyone may");
    run(anonymous.create_file("hello.txt")).expect("write as a guest");
    assert!(server.share("public").join("hello.txt").exists());

    let kept_out = run(Smb::open(&config(&server, "one", None, &[])))
        .err()
        .expect("only the user may");
    assert!(
        matches!(
            kept_out.kind,
            ErrorKind::RemoteFailed | ErrorKind::RemoteLoginRefused
        ),
        "{kept_out:?}"
    );
}

#[test]
fn a_missing_share_or_folder_is_a_settings_problem() {
    let server = shared_server!();
    let folder = server.folder("one", "missing");
    fs::write(server.share("one").join(&folder).join("file"), b"f").unwrap();

    for (share, root, says) in [
        ("nope", None, "no share named nope"),
        ("one", Some(format!("{folder}/absent")), "doesn't exist"),
        (
            "one",
            Some(format!("{folder}/file")),
            "a file, not a folder",
        ),
    ] {
        let error = open(server, share, root.as_deref()).err().expect("refused");
        assert_eq!(error.kind, ErrorKind::RemoteConfig, "{share} {root:?}");
        assert!(error.message.contains(says), "{}", error.message);
    }
    assert!(!server.share("one").join(&folder).join("absent").exists());
}

#[test]
fn a_dropped_connection_is_made_again() {
    let server = own_server!();
    let folder = server.folder("one", "drop");
    fs::write(server.share("one").join(&folder).join("a"), b"a").unwrap();
    let smb = open(&server, "one", Some(&folder)).unwrap();
    assert_eq!(list(&smb, "").len(), 1);

    server.drop_connections();
    assert!(eventually(|| run(smb.stat("a")).is_ok()));
    assert_eq!(list(&smb, "").len(), 1);
    assert_eq!(server.connections(), 1, "the lost connection was replaced");
}

#[test]
fn transfers_get_a_connection_of_their_own_when_the_first_starts() {
    let server = own_server!();
    let folder = server.folder("one", "roles");
    fs::write(server.share("one").join(&folder).join("a"), b"abc").unwrap();
    let browse = open(&server, "one", Some(&folder)).unwrap();
    let transfer = browse.for_role(Role::Transfer);
    assert_eq!(list(&browse, "").len(), 1);
    assert_eq!(server.connections(), 1);

    let reader = run(transfer.open_read("a")).unwrap();
    assert_eq!(&run(reader.read(0..3)).unwrap()[..], b"abc");
    assert_eq!(list(&browse, "").len(), 1);
    let again = run(transfer.open_read("a")).unwrap();
    assert_eq!(&run(again.read(1..3)).unwrap()[..], b"bc");

    assert_eq!(server.connections(), 2);
}

#[test]
fn a_move_between_shares_is_a_copy_and_a_delete() {
    use crate::provider::transfer;
    use crate::remote::RemoteRef;
    use std::sync::Arc;

    let server = shared_server!();
    let one = server.folder("one", "move");
    let two = server.folder("two", "move");
    let from = server.share("one").join(&one);
    fs::write(from.join("a.txt"), b"abc").unwrap();
    fs::create_dir_all(from.join("dir/deep")).unwrap();
    fs::write(from.join("dir/deep/b.txt"), b"b").unwrap();
    let smb = open(server, "", None).unwrap();
    let at = |inner: String| RemoteRef {
        remote: "nas".to_string(),
        inner,
    };

    for name in ["a.txt", "dir"] {
        let target = smb.clone();
        run(transfer::move_across(
            &smb,
            &at(format!("one/{one}/{name}")),
            &at(format!("two/{two}/{name}")),
            || async move { Ok(Arc::new(target) as Arc<dyn Provider>) },
            false,
            &crate::jobs::TransferControl::default(),
        ))
        .unwrap_or_else(|error| panic!("move {name}: {error:?}"));
    }

    let to = server.share("two").join(&two);
    assert_eq!(fs::read(to.join("a.txt")).unwrap(), b"abc");
    assert_eq!(fs::read(to.join("dir/deep/b.txt")).unwrap(), b"b");
    assert_eq!(
        fs::read_dir(&from).unwrap().count(),
        0,
        "nothing is left behind"
    );
}

#[test]
fn a_drag_moves_within_one_share_and_copies_between_shares() {
    use crate::remote::Remotes;
    use crate::transfer::same_device;

    let server = shared_server!();
    let one = server.folder("one", "device");
    let two = server.folder("two", "device");
    let remotes = Remotes::default();
    remotes.register(config(server, "", None, &LOGIN)).unwrap();
    let same = |paths: &[&str], into: &str| {
        let paths = paths.iter().map(|path| path.to_string()).collect();
        run(same_device(&remotes, paths, into.to_string())).expect("compare devices")
    };
    let a = format!("remote://nas/one/{one}/a.txt");
    let b = format!("remote://nas/two/{two}/b.txt");

    assert!(same(&[&a], &format!("remote://nas/one/{one}/sub")));
    assert!(same(&[&a], "remote://nas/ONE"), "share names ignore case");
    assert!(!same(&[&a], &format!("remote://nas/two/{two}")));
    assert!(!same(&[&a, &b], &format!("remote://nas/one/{one}")));
    assert!(
        !same(&[&a], "remote://nas"),
        "the top of a server holds only shares"
    );
    assert!(!same(&[&a], "/tmp"));
    assert!(!same(&["/tmp/a.txt"], &format!("remote://nas/one/{one}")));
}

#[test]
fn a_connection_made_while_saving_is_the_one_the_remote_then_uses() {
    use crate::provider::registry::{Conn, Connections};

    let server = own_server!();
    let folder = server.folder("one", "save");
    fs::write(server.share("one").join(&folder).join("a"), b"a").unwrap();
    let config = config(&server, "one", Some(&folder), &LOGIN);
    let connections = Connections::default();
    let checked = run(Smb::open(&config)).expect("connect");

    connections.adopt(&config, Conn::Smb(checked));
    let browse = run(connections.connect(&config, Role::Browse)).unwrap();
    let transfer = run(connections.connect(&config, Role::Transfer)).unwrap();

    // Browsing reuses the connection made while saving.
    assert!(run(browse.stat("a")).unwrap().is_file());
    assert_eq!(server.connections(), 1);

    // A transfer makes its own, once.
    assert!(run(transfer.stat("a")).unwrap().is_file());
    assert!(run(transfer.stat("a")).unwrap().is_file());
    assert_eq!(server.connections(), 2);
}

#[test]
fn a_server_s_share_names_are_kept_for_a_minute() {
    let start = Instant::now();
    let mut kept = super::Kept::default();
    assert_eq!(kept.get(start), None);

    kept.put(start, vec!["Media".to_string()]);
    assert_eq!(kept.get(start), Some(vec!["Media".to_string()]));
    assert_eq!(
        kept.get(start + super::KEEP_SHARE_NAMES - Duration::from_millis(1)),
        Some(vec!["Media".to_string()])
    );
    assert_eq!(kept.get(start + super::KEEP_SHARE_NAMES), None);
}

/// Gives the local file `path` the modified time `at`.
fn touch(path: &std::path::Path, at: std::time::SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(at))
        .unwrap();
}

fn modified(path: &std::path::Path) -> std::time::SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn uploads_downloads_and_copies_on_the_server_keep_their_modified_times() {
    use crate::backend::scratch::Scratch;
    use crate::copier::Symlinks;
    use crate::jobs::TransferControl;
    use crate::provider::transfer;
    use crate::remote::RemoteRef;
    use std::sync::Arc;
    use std::time::UNIX_EPOCH;

    let server = shared_server!();
    let one = server.folder("one", "times");
    let real = server.share("one").join(&one);
    let smb = open(server, "", None).unwrap();
    let local = Scratch::new("smb-times");
    let at = |name: &str| RemoteRef {
        remote: "nas".to_string(),
        inner: format!("one/{one}/{name}"),
    };
    let then = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let ctl = TransferControl::default();

    // Up, new and replacing; SMB keeps tenths of a microsecond.
    let source = local.join("up.txt");
    fs::write(&source, b"up").unwrap();
    touch(&source, then + Duration::from_millis(700));
    run(transfer::copy_up(
        &smb,
        &source,
        &at("up.txt"),
        false,
        Symlinks::Preserve,
        &ctl,
    ))
    .unwrap();
    assert_eq!(
        modified(&real.join("up.txt")),
        then + Duration::from_millis(700)
    );
    touch(&source, then + Duration::from_secs(60));
    run(transfer::copy_up(
        &smb,
        &source,
        &at("up.txt"),
        true,
        Symlinks::Preserve,
        &ctl,
    ))
    .unwrap();
    assert_eq!(
        modified(&real.join("up.txt")),
        then + Duration::from_secs(60)
    );

    // Down, new and replacing; whole seconds, as SMB's times are read.
    fs::write(real.join("down.txt"), b"down").unwrap();
    touch(&real.join("down.txt"), then);
    let target = local.join("down.txt");
    run(transfer::copy_down(
        &smb,
        &at("down.txt"),
        &target,
        false,
        &ctl,
    ))
    .unwrap();
    assert_eq!(modified(&target), then);
    touch(&real.join("down.txt"), then + Duration::from_secs(5));
    run(transfer::copy_down(
        &smb,
        &at("down.txt"),
        &target,
        true,
        &ctl,
    ))
    .unwrap();
    assert_eq!(modified(&target), then + Duration::from_secs(5));

    // A copy on the server within the share.
    let target = smb.clone();
    run(transfer::copy_across(
        &smb,
        &at("down.txt"),
        &at("again.txt"),
        || async move { Ok(Arc::new(target) as Arc<dyn Provider>) },
        false,
        &ctl,
    ))
    .unwrap();
    assert_eq!(
        modified(&real.join("again.txt")),
        then + Duration::from_secs(5)
    );
}

/// How big a file the server copies for the progress tests: big enough to
/// take a few of the test's ticks, kept sparse on disk.
const BIG: u64 = 256 * 1024 * 1024;

/// Starts copying `film.mkv` to `copy.mkv` on the server, for the job
/// `job`, through the stage `stage` when given.
fn copy_big_file(
    smb: &Smb,
    job: &JobCtx,
    stage: Option<&str>,
) -> std::thread::JoinHandle<Result<()>> {
    use crate::jobs::TransferControl;
    use crate::provider::transfer;
    use crate::remote::RemoteRef;
    use std::sync::Arc;

    let smb = smb.clone();
    let ctl = TransferControl::of(job).staged(stage.map(str::to_string));
    std::thread::spawn(move || {
        let at = |inner: &str| RemoteRef {
            remote: "nas".to_string(),
            inner: inner.to_string(),
        };
        let target = smb.clone();
        run(transfer::copy_across(
            &smb,
            &at("film.mkv"),
            &at("copy.mkv"),
            || async move { Ok(Arc::new(target) as Arc<dyn Provider>) },
            false,
            &ctl,
        ))
    })
}

/// A share folder holding a sparse `film.mkv` of [`BIG`] bytes, its path on
/// disk, and a job counted to copy it.
fn big_file_and_job(server: &Server, label: &str) -> (Smb, PathBuf, Jobs, JobCtx) {
    let (smb, folder) = open_folder(server, label);
    let real = server.share("one").join(folder);
    fs::File::create(real.join("film.mkv"))
        .and_then(|file| file.set_len(BIG))
        .unwrap();
    let jobs = Jobs::default();
    let job = JobCtx::detached(jobs.clone(), Some(label.to_string()));
    job.meter().counted(BIG, 1);
    (smb.for_role(Role::Transfer), real, jobs, job)
}

// A big copy within one share sat at 0% until it was done.
#[test]
fn a_copy_on_the_server_shows_its_progress_as_it_goes() {
    let server = shared_server!();
    let (smb, real, _jobs, job) = big_file_and_job(server, "copy-progress");

    let copy = copy_big_file(&smb, &job, None);
    let mut partway = 0;
    while !copy.is_finished() {
        let done = job.meter().snapshot().processed_bytes;
        if done > 0 && done < BIG {
            partway += 1;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    copy.join().unwrap().expect("copied on the server");

    assert!(partway > 0, "the progress moved before the copy was done");
    assert_eq!(job.meter().snapshot().processed_bytes, BIG);
    assert_eq!(fs::metadata(real.join("copy.mkv")).unwrap().len(), BIG);
}

#[test]
fn a_cancel_stops_a_copy_on_the_server_and_leaves_no_stage() {
    let server = shared_server!();
    let (smb, real, jobs, job) = big_file_and_job(server, "copy-cancel");

    let copy = copy_big_file(&smb, &job, Some(".phyle-stage-cancel"));
    while !copy.is_finished() && job.meter().snapshot().processed_bytes == 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    jobs.cancel("copy-cancel");
    let error = copy.join().unwrap().expect_err("the copy was cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    let left = || {
        fs::read_dir(&real)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
    };
    assert!(eventually(|| left() == ["film.mkv"]), "left: {:?}", left());
    assert!(job.meter().snapshot().processed_bytes < BIG);
}

#[test]
fn a_paused_copy_on_the_server_holds_until_it_is_resumed() {
    let server = shared_server!();
    let (smb, real, jobs, job) = big_file_and_job(server, "copy-pause");
    let copied = || fs::metadata(real.join("copy.mkv")).map_or(0, |found| found.len());

    let copy = copy_big_file(&smb, &job, None);
    while !copy.is_finished() && job.meter().snapshot().processed_bytes == 0 {
        std::thread::sleep(Duration::from_millis(1));
    }
    jobs.pause("copy-pause");
    // The chunk under way finishes, then nothing more is copied.
    std::thread::sleep(Duration::from_millis(100));
    let held = copied();
    std::thread::sleep(Duration::from_millis(200));

    assert_eq!(copied(), held);
    assert!(held < BIG, "the copy was paused partway");
    assert!(!copy.is_finished());
    jobs.resume("copy-pause");
    copy.join().unwrap().expect("copied once resumed");
    assert_eq!(copied(), BIG);
    assert_eq!(job.meter().snapshot().processed_bytes, BIG);
}
