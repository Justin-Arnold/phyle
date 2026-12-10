//! Tests of the SFTP provider against a server run inside the test. None of
//! them reads the user's `~/.ssh`: each gives the provider its own
//! `known_hosts`, keys and settings.

pub mod keys;
pub mod server;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures::{StreamExt, TryStreamExt};

use super::known_hosts::{self, fingerprint, HostKeys};
use super::target::{Agent, Auth, Settings, Strict, Target};
use super::Sftp;
use crate::backend::scratch::Scratch;
use crate::error::{ErrorKind, Result};
use crate::model::EntryKind;
use crate::provider::stage;
use crate::provider::tests::{
    reads_walks_and_lookups, renames_only_onto_free_names, run, single_operations,
};
use crate::provider::{Provider, Role};
use server::{Options, Server, HOME, USER};

const PASSWORD: &str = "hunter2";

/// A test server, and a stand-in for the user's `~/.ssh`.
struct Fixture {
    server: Server,
    ssh: Scratch,
    host_keys: Arc<HostKeys>,
    strict: Strict,
    agent: Agent,
    identity_files: Vec<PathBuf>,
}

impl Fixture {
    /// A server whose key is already in `known_hosts`.
    fn start(options: Options) -> Self {
        let fixture = Self::start_unknown(options);
        known_hosts::append(
            &fixture.known_hosts(),
            &fixture.settings().known_hosts_name(),
            &fixture.server.host_key,
            false,
        )
        .unwrap();
        fixture
    }

    /// A server `known_hosts` doesn't have.
    fn start_unknown(options: Options) -> Self {
        Self {
            server: run(Server::start(options)),
            ssh: Scratch::new("sftp-client"),
            host_keys: Arc::new(HostKeys::default()),
            strict: Strict::Ask,
            agent: Agent::None,
            identity_files: Vec::new(),
        }
    }

    fn known_hosts(&self) -> PathBuf {
        self.ssh.join("known_hosts")
    }

    fn settings(&self) -> Settings {
        let mut settings = Settings::defaults("127.0.0.1");
        settings.user = USER.to_string();
        settings.port = self.server.port;
        settings.identity_files = self.identity_files.clone();
        settings.agent = self.agent.clone();
        settings.user_known_hosts = vec![self.known_hosts()];
        settings.global_known_hosts = Vec::new();
        settings.strict = self.strict;
        settings
    }

    fn target(&self, auth: Auth, root: Option<&str>) -> Target {
        Target {
            remote: "box".to_string(),
            name: "Box".to_string(),
            host: "127.0.0.1".to_string(),
            port: Some(self.server.port),
            user: Some(USER.to_string()),
            auth,
            root: root.map(str::to_string),
        }
    }

    fn open(&self, auth: Auth, root: Option<&str>) -> Result<Sftp> {
        run(Sftp::open_with(
            self.target(auth, root),
            self.settings(),
            self.host_keys.clone(),
        ))
    }

    /// The remote with the password, at `root`.
    fn open_at(&self, root: &str) -> Sftp {
        fs::create_dir_all(self.server.real(root)).unwrap();
        self.open(password(), Some(root)).expect("connect")
    }

    /// Writes a key file in the fake `~/.ssh`.
    fn key_file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.ssh.join(name);
        fs::write(&path, text).unwrap();
        path
    }
}

fn password() -> Auth {
    Auth::Password(Some(PASSWORD.to_string()))
}

fn list(provider: &Sftp, inner: &str) -> Vec<crate::model::Entry> {
    let mut entries: Vec<_> =
        run(async { provider.list(inner).await.expect("list").try_concat().await })
            .expect("read the listing");
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

/// Waits up to two seconds for `done`.
fn eventually(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..200 {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    done()
}

#[test]
fn sftp_does_the_single_operations() {
    let fixture = Fixture::start(Options::default());
    let sftp = fixture.open_at("/data");

    single_operations(&sftp, &fixture.server.real("/data"), str::to_string);
}

#[test]
fn sftp_renames_only_onto_free_names_with_or_without_posix_rename() {
    for posix_rename in [true, false] {
        let fixture = Fixture::start(Options {
            posix_rename,
            ..Options::default()
        });
        let sftp = fixture.open_at("/data");

        renames_only_onto_free_names(&sftp, &fixture.server.real("/data"), str::to_string);
    }
}

#[test]
fn sftp_reads_ranges_walks_and_tells_absent_from_failed() {
    let fixture = Fixture::start(Options::default());
    let sftp = fixture.open_at("/data");

    reads_walks_and_lookups(&sftp, &fixture.server.real("/data"));
}

#[test]
fn a_big_folder_arrives_in_batches_and_a_dropped_listing_closes_its_handle() {
    let fixture = Fixture::start(Options::default());
    let sftp = fixture.open_at("/big");
    for index in 0..1000 {
        fs::write(fixture.server.real(&format!("/big/{index:04}")), b"x").unwrap();
    }

    let batches: Vec<_> =
        run(async { sftp.list("").await.unwrap().try_collect::<Vec<_>>().await }).unwrap();
    assert!(batches.len() >= 10, "{} batches", batches.len());
    assert_eq!(batches.iter().map(Vec::len).sum::<usize>(), 1000);
    assert!(eventually(|| fixture.server.open_handles() == 0));

    run(async {
        let mut listing = sftp.list("").await.unwrap();
        listing.next().await.unwrap().unwrap();
    });
    assert!(
        eventually(|| fixture.server.open_handles() == 0),
        "the stopped listing's folder was closed"
    );
}

#[test]
fn reads_follow_on_and_jump() {
    let fixture = Fixture::start(Options::default());
    let sftp = fixture.open_at("/data");
    let content: Vec<u8> = (0..3_000_000u32).map(|index| (index % 251) as u8).collect();
    fs::write(fixture.server.real("/data/big.bin"), &content).unwrap();

    let reader = run(sftp.open_read("big.bin")).unwrap();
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
        run(reader.read(2_999_990..3_000_100)).unwrap().len(),
        10,
        "a read past the end is short"
    );
    assert!(run(reader.read(3_000_000..3_000_010)).unwrap().is_empty());

    drop(reader);
    assert!(eventually(|| fixture.server.open_handles() == 0));
}

#[test]
fn writes_go_in_order_and_refuse_to_replace_when_asked() {
    let fixture = Fixture::start(Options::default());
    let sftp = fixture.open_at("/data");
    let content: Vec<u8> = (0..1_500_000u32).map(|index| (index % 253) as u8).collect();

    run(async {
        let mut writer = sftp.open_write("new.bin", true).await.unwrap();
        for piece in content.chunks(300_000) {
            writer.write(Bytes::copy_from_slice(piece)).await.unwrap();
        }
        assert_eq!(writer.close().await.unwrap(), content.len() as u64);
    });
    assert!(fs::read(fixture.server.real("/data/new.bin")).unwrap() == content);

    let refused = run(sftp.open_write("new.bin", true))
        .err()
        .expect("it's there");
    assert_eq!(refused.kind, ErrorKind::Exists);
    assert!(eventually(|| fixture.server.open_handles() == 0));
}

fn replace(sftp: &Sftp, target: &str, bytes: &'static [u8]) {
    run(async {
        let mut staged = stage::open(sftp, target, true, None).await.unwrap();
        staged.write(sftp, Bytes::from_static(bytes)).await.unwrap();
        staged
            .finish(sftp, bytes.len() as u64, &mut |_| Ok(()))
            .await
            .unwrap();
    });
}

#[test]
fn a_staged_write_replaces_a_file_with_or_without_posix_rename() {
    for posix_rename in [true, false] {
        let fixture = Fixture::start(Options {
            posix_rename,
            ..Options::default()
        });
        let sftp = fixture.open_at("/data");
        fs::write(fixture.server.real("/data/f.txt"), b"old").unwrap();

        replace(&sftp, "f.txt", b"new contents");

        assert_eq!(
            fs::read(fixture.server.real("/data/f.txt")).unwrap(),
            b"new contents"
        );
        let left = fs::read_dir(fixture.server.real("/data")).unwrap().count();
        assert_eq!(
            left, 1,
            "no stage file is left (posix-rename {posix_rename})"
        );
    }
}

#[test]
fn chmod_and_details_show_the_mode_and_symlinks_show_what_they_point_to() {
    use std::os::unix::fs::{symlink, PermissionsExt};

    let fixture = Fixture::start(Options::default());
    let sftp = fixture.open_at("/data");
    fs::create_dir(fixture.server.real("/data/folder")).unwrap();
    fs::write(fixture.server.real("/data/file"), b"12345").unwrap();
    symlink("folder", fixture.server.real("/data/to-folder")).unwrap();
    symlink("missing", fixture.server.real("/data/broken")).unwrap();

    run(sftp.chmod("file", 0o640, false)).unwrap();
    let mode = fs::metadata(fixture.server.real("/data/file"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o640);
    let details = run(sftp.details("file")).unwrap();
    assert_eq!(details.permissions.unwrap().symbolic, "rw-r-----");
    assert_eq!(details.size, Some(5));

    let refused = run(sftp.chmod("folder", 0o700, true)).unwrap_err();
    assert_eq!(refused.kind, ErrorKind::Unsupported);

    let entries = list(&sftp, "");
    let kinds: Vec<_> = entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.kind, entry.is_symlink))
        .collect();
    assert_eq!(
        kinds,
        [
            ("broken", EntryKind::Symlink, true),
            ("file", EntryKind::File, false),
            ("folder", EntryKind::Directory, false),
            ("to-folder", EntryKind::Directory, true),
        ]
    );
    assert_eq!(entries[1].size, Some(5));
    assert!(run(sftp.details("to-folder")).unwrap().is_symlink);
}

#[test]
fn a_password_login_is_refused_plainly_and_a_locked_keyring_never_falls_back() {
    let fixture = Fixture::start(Options::default());

    let refused = fixture
        .open(Auth::Password(Some("wrong".to_string())), None)
        .err()
        .expect("a wrong password");
    assert_eq!(refused.kind, ErrorKind::RemoteLoginRefused);

    let locked = fixture
        .open(Auth::Password(None), None)
        .err()
        .expect("no password");
    assert_eq!(locked.kind, ErrorKind::RemoteLoginRefused);
    assert!(locked.message.contains("keyring"), "{}", locked.message);
    assert_eq!(fixture.server.log(), ["password"], "nothing else was tried");
}

#[test]
fn a_password_is_given_to_a_single_hidden_prompt() {
    let fixture = Fixture::start(Options {
        password: None,
        interactive_password: Some(PASSWORD.to_string()),
        ..Options::default()
    });

    fixture.open(password(), None).expect("connect");
    assert_eq!(fixture.server.log(), ["password", "interactive"]);
}

#[test]
fn a_key_file_signs_in_and_an_encrypted_one_needs_its_passphrase() {
    let key = keys::user(1);
    let fixture = Fixture::start(Options {
        password: None,
        keys: vec![key.public_key().clone()],
        ..Options::default()
    });
    let plain = fixture.key_file("id_plain", &keys::openssh(&key));
    let locked = fixture.key_file("id_locked", &keys::openssh(&keys::encrypted(&key, "pass")));
    let key_auth = |path: &Path, passphrase: Option<&str>| Auth::Key {
        path: path.to_path_buf(),
        passphrase: passphrase.map(str::to_string),
    };

    fixture
        .open(key_auth(&plain, None), None)
        .expect("a plain key");
    fixture
        .open(key_auth(&locked, Some("pass")), None)
        .expect("an encrypted key with its passphrase");

    let without = fixture.open(key_auth(&locked, None), None).err().unwrap();
    assert_eq!(without.kind, ErrorKind::RemoteLoginRefused);
    assert!(
        without.message.contains("passphrase"),
        "{}",
        without.message
    );
    let wrong = fixture
        .open(key_auth(&locked, Some("nope")), None)
        .err()
        .unwrap();
    assert_eq!(wrong.kind, ErrorKind::RemoteLoginRefused);

    let other = fixture.key_file("id_other", &keys::openssh(&keys::user(2)));
    let refused = fixture.open(key_auth(&other, None), None).err().unwrap();
    assert_eq!(refused.kind, ErrorKind::RemoteLoginRefused);
}

#[derive(Clone)]
struct TestAgent;

impl russh::keys::agent::server::Agent for TestAgent {}

#[test]
fn the_chosen_agent_key_is_the_only_one_offered() {
    use russh::keys::agent::client::AgentClient;
    use tokio::net::UnixListener;

    let chosen = keys::user(2);
    let mut fixture = Fixture::start(Options {
        password: None,
        keys: vec![chosen.public_key().clone()],
        ..Options::default()
    });
    let socket = fixture.ssh.join("agent.sock");
    run(async {
        let listener = UnixListener::bind(&socket).unwrap();
        let incoming = Box::pin(futures::stream::unfold(listener, |listener| async move {
            let accepted = listener.accept().await.map(|(stream, _)| stream);
            Some((accepted, listener))
        }));
        tokio::spawn(russh::keys::agent::server::serve(incoming, TestAgent));
        let mut agent = AgentClient::connect_uds(&socket).await.unwrap();
        agent.add_identity(&keys::user(1), &[]).await.unwrap();
        agent.add_identity(&chosen, &[]).await.unwrap();
    });
    fixture.agent = Agent::Socket(socket);

    let wanted = fingerprint(chosen.public_key());
    fixture
        .open(
            Auth::Agent {
                fingerprint: wanted,
            },
            None,
        )
        .expect("the agent signs with the chosen key");
    let other = fingerprint(keys::user(1).public_key());
    assert!(
        fixture
            .server
            .log()
            .iter()
            .all(|line| !line.contains(&other)),
        "{:?}",
        fixture.server.log()
    );

    let gone = fixture
        .open(
            Auth::Agent {
                fingerprint: "SHA256:gone".to_string(),
            },
            None,
        )
        .err()
        .unwrap();
    assert_eq!(gone.kind, ErrorKind::RemoteLoginRefused);
}

#[test]
fn ssh_settings_try_each_key_file_in_turn() {
    let taken = keys::user(3);
    let mut fixture = Fixture::start(Options {
        password: None,
        keys: vec![taken.public_key().clone()],
        ..Options::default()
    });
    let first = fixture.key_file("id_first", &keys::openssh(&keys::user(4)));
    let second = fixture.key_file("id_second", &keys::openssh(&taken));
    fixture.identity_files = vec![fixture.ssh.join("id_missing"), first, second];

    fixture
        .open(Auth::Ssh, None)
        .expect("the second key is taken");
    let mut tried: Vec<String> = fixture
        .server
        .log()
        .into_iter()
        .filter_map(|line| line.split_once(' ').map(|(_, key)| key.to_string()))
        .collect();
    tried.dedup();
    assert_eq!(
        tried,
        [
            fingerprint(keys::user(4).public_key()),
            fingerprint(taken.public_key()),
        ]
    );
}

#[test]
fn an_unknown_server_key_is_held_until_trusted() {
    let fixture = Fixture::start_unknown(Options::default());

    let unknown = fixture
        .open(password(), None)
        .err()
        .expect("not trusted yet");
    assert_eq!(unknown.kind, ErrorKind::RemoteHostKeyUnknown);
    assert!(fixture.server.log().is_empty(), "no login was tried");
    let pending = fixture
        .host_keys
        .pending("box")
        .expect("held for the remote");
    assert_eq!(pending.fingerprint, fingerprint(&fixture.server.host_key));
    assert_eq!(pending.port, fixture.server.port);

    assert!(fixture.host_keys.trust("box", "SHA256:other").is_err());
    fixture
        .host_keys
        .trust("box", &pending.fingerprint)
        .unwrap();
    let recorded = fs::read_to_string(fixture.known_hosts()).unwrap();
    assert!(recorded.starts_with(&format!("[127.0.0.1]:{} ssh-ed25519 ", fixture.server.port)));

    fixture.open(password(), None).expect("trusted now");
}

#[test]
fn a_changed_server_key_is_refused() {
    let fixture = Fixture::start_unknown(Options::default());
    known_hosts::append(
        &fixture.known_hosts(),
        &fixture.settings().known_hosts_name(),
        keys::user(99).public_key(),
        false,
    )
    .unwrap();
    let before = fs::read_to_string(fixture.known_hosts()).unwrap();

    let changed = fixture.open(password(), None).err().expect("refused");
    assert_eq!(changed.kind, ErrorKind::RemoteHostKeyChanged);
    assert!(
        changed.message.contains("ssh-keygen -R"),
        "{}",
        changed.message
    );
    assert!(fixture.host_keys.pending("box").is_none());
    assert_eq!(fs::read_to_string(fixture.known_hosts()).unwrap(), before);
}

#[test]
fn strict_host_key_checking_records_or_refuses_without_asking() {
    let mut fixture = Fixture::start_unknown(Options::default());
    fixture.strict = Strict::Yes;
    let refused = fixture.open(password(), None).err().expect("refused");
    assert_eq!(refused.kind, ErrorKind::RemoteHostKeyUnknown);
    assert!(
        fixture.host_keys.pending("box").is_none(),
        "nothing to trust"
    );
    assert!(!fixture.known_hosts().exists());

    fixture.strict = Strict::AcceptNew;
    fixture
        .open(password(), None)
        .expect("recorded and connected");
    assert!(fs::read_to_string(fixture.known_hosts())
        .unwrap()
        .contains("ssh-ed25519"));
}

#[test]
fn a_dropped_connection_is_made_again() {
    let fixture = Fixture::start(Options::default());
    let sftp = fixture.open_at("/data");
    fs::write(fixture.server.real("/data/a"), b"a").unwrap();
    assert_eq!(list(&sftp, "").len(), 1);

    run(fixture.server.drop_connections());
    assert!(eventually(|| run(sftp.stat("a")).is_ok()));
    assert_eq!(list(&sftp, "").len(), 1);
    assert_eq!(fixture.server.connections(), 2);
}

#[test]
fn transfers_get_a_connection_of_their_own_when_the_first_starts() {
    let fixture = Fixture::start(Options::default());
    let browse = fixture.open_at("/data");
    fs::write(fixture.server.real("/data/a"), b"abc").unwrap();
    let transfer = browse.for_role(Role::Transfer);
    assert_eq!(list(&browse, "").len(), 1);
    assert_eq!(fixture.server.connections(), 1);

    let reader = run(transfer.open_read("a")).unwrap();
    assert_eq!(&run(reader.read(0..3)).unwrap()[..], b"abc");
    assert_eq!(list(&browse, "").len(), 1);
    let again = run(transfer.open_read("a")).unwrap();
    assert_eq!(&run(again.read(1..3)).unwrap()[..], b"bc");

    assert_eq!(fixture.server.connections(), 2);
    assert_eq!(fixture.server.log(), ["password", "password"]);
}

#[test]
fn without_a_folder_the_remote_is_the_whole_server_and_opens_at_home() {
    let fixture = Fixture::start(Options::default());
    let sftp = fixture.open(password(), None).expect("connect");

    assert_eq!(sftp.home(), "remote://box/home/tester");
    let top: Vec<_> = list(&sftp, "")
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(top, ["home"]);
    assert!(run(sftp.stat(HOME.trim_start_matches('/')))
        .unwrap()
        .is_dir());
}

#[test]
fn a_relative_folder_is_read_from_home_and_a_missing_one_is_never_made() {
    let fixture = Fixture::start(Options::default());
    fs::create_dir_all(fixture.server.real(&format!("{HOME}/docs"))).unwrap();
    fs::write(fixture.server.real(&format!("{HOME}/docs/note")), b"n").unwrap();

    let docs = fixture.open(password(), Some("docs")).expect("connect");
    assert_eq!(docs.home(), "remote://box/");
    assert_eq!(list(&docs, "")[0].name, "note");

    let missing = fixture.open(password(), Some("/nope")).err().unwrap();
    assert_eq!(missing.kind, ErrorKind::RemoteConfig);
    assert!(!fixture.server.real("/nope").exists());

    let escape = run(docs.stat("../..")).unwrap_err();
    assert_eq!(escape.kind, ErrorKind::InvalidPath);
}

#[test]
fn a_connection_made_while_saving_is_the_one_the_remote_then_uses() {
    use crate::provider::registry::{Conn, Connections};
    use crate::remote::RemoteConfig;

    let fixture = Fixture::start(Options::default());
    fs::write(fixture.server.real(&format!("{HOME}/a")), b"a").unwrap();
    let config = RemoteConfig {
        id: "box".to_string(),
        name: "Box".to_string(),
        scheme: "sftp".to_string(),
        root: None,
        options: Default::default(),
    };
    let connections = Connections::default();
    let checked = fixture.open(password(), None).expect("connect");

    connections.adopt(&config, Conn::Sftp(checked));
    let browse = run(connections.connect(&config, Role::Browse)).unwrap();
    let transfer = run(connections.connect(&config, Role::Transfer)).unwrap();

    // Browsing reuses the connection made while saving.
    assert!(run(browse.stat("home/tester/a")).unwrap().is_file());
    assert_eq!(fixture.server.connections(), 1);
    assert_eq!(fixture.server.log(), ["password"]);

    // A transfer makes its own, once.
    assert!(run(transfer.stat("home/tester/a")).unwrap().is_file());
    assert!(run(transfer.stat("home/tester/a")).unwrap().is_file());
    assert_eq!(fixture.server.connections(), 2);
}
