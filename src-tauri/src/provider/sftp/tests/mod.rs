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
use super::target::{Agent, Auth, Proxy, Settings, Strict, Target};
use super::Sftp;
use crate::backend::scratch::Scratch;
use crate::error::{ErrorKind, Result};
use crate::model::EntryKind;
use crate::provider::prompt::{quietly, Asker, Question, Questions, Unanswered};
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
    /// Who answers what the server asks besides the sign-in.
    asker: Option<Arc<dyn Asker>>,
    /// The jump hosts on the way, as `follow` gives them.
    through: Vec<Settings>,
    /// The `ProxyCommand` the server is reached through.
    proxy: Option<Proxy>,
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
            asker: None,
            through: Vec::new(),
            proxy: None,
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
        settings.through = self.through.clone();
        settings.proxy = self.proxy.clone();
        settings
    }

    /// Settings for `jump`, a jump host on the way, offering the key file
    /// `key`, its key not trusted yet.
    fn jump_settings(&self, jump: &Server, key: Option<&Path>) -> Settings {
        let mut settings = Settings::defaults("127.0.0.1");
        settings.user = USER.to_string();
        settings.port = jump.port;
        settings.identity_files = key.into_iter().map(Path::to_path_buf).collect();
        settings.identities_only = true;
        settings.agent = Agent::None;
        settings.user_known_hosts = vec![self.known_hosts()];
        settings.global_known_hosts = Vec::new();
        settings.strict = self.strict;
        settings
    }

    /// Sends the connection through `jump`, its key trusted.
    fn through_trusted(&mut self, jump: &Server, key: Option<&Path>) {
        let settings = self.jump_settings(jump, key);
        known_hosts::append(
            &self.known_hosts(),
            &settings.known_hosts_name(),
            &jump.host_key,
            false,
        )
        .unwrap();
        self.through = vec![settings];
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
            self.asker.clone(),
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

/// Gives the local file `path` the modified time `at`.
fn touch(path: &Path, at: std::time::SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_modified(at))
        .unwrap();
}

fn modified(path: &Path) -> std::time::SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

#[test]
fn uploads_downloads_and_replacements_keep_their_modified_times() {
    use crate::copier::Symlinks;
    use crate::jobs::TransferControl;
    use crate::provider::transfer;
    use crate::remote::RemoteRef;
    use std::time::{SystemTime, UNIX_EPOCH};

    let fixture = Fixture::start(Options::default());
    let sftp = fixture.open_at("/data");
    let local = Scratch::new("sftp-times");
    let at = |inner: &str| RemoteRef {
        remote: "box".to_string(),
        inner: inner.to_string(),
    };
    let then = UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    let ctl = TransferControl::default();

    // Up, new and replacing; SFTP keeps whole seconds.
    let source = local.join("up.txt");
    fs::write(&source, b"up").unwrap();
    touch(&source, then + Duration::from_millis(700));
    run(transfer::copy_up(
        &sftp,
        &source,
        &at("up.txt"),
        false,
        Symlinks::Preserve,
        &ctl,
    ))
    .unwrap();
    assert_eq!(modified(&fixture.server.real("/data/up.txt")), then);
    touch(&source, then + Duration::from_secs(60));
    run(transfer::copy_up(
        &sftp,
        &source,
        &at("up.txt"),
        true,
        Symlinks::Preserve,
        &ctl,
    ))
    .unwrap();
    assert_eq!(
        modified(&fixture.server.real("/data/up.txt")),
        then + Duration::from_secs(60),
        "a replacement keeps its source's time too"
    );
    let access = fs::metadata(fixture.server.real("/data/up.txt"))
        .unwrap()
        .accessed()
        .unwrap();
    assert!(
        access > SystemTime::now() - Duration::from_secs(60),
        "accessed now"
    );

    // Down, new and replacing.
    let remote = fixture.server.real("/data/down.txt");
    fs::write(&remote, b"down").unwrap();
    touch(&remote, then);
    let target = local.join("down.txt");
    run(transfer::copy_down(
        &sftp,
        &at("down.txt"),
        &target,
        false,
        &ctl,
    ))
    .unwrap();
    assert_eq!(modified(&target), then);
    touch(&remote, then + Duration::from_secs(5));
    run(transfer::copy_down(
        &sftp,
        &at("down.txt"),
        &target,
        true,
        &ctl,
    ))
    .unwrap();
    assert_eq!(modified(&target), then + Duration::from_secs(5));

    // Across, on one remote: streamed, as SFTP has no copy on the server.
    let target = sftp.clone();
    run(transfer::copy_across(
        &sftp,
        &at("down.txt"),
        &at("again.txt"),
        || async move { Ok(Arc::new(target) as Arc<dyn Provider>) },
        false,
        &ctl,
    ))
    .unwrap();
    assert_eq!(
        modified(&fixture.server.real("/data/again.txt")),
        then + Duration::from_secs(5)
    );
}

/// Answers a server's questions from a script, keeping what it was asked.
#[derive(Default)]
struct Scripted {
    answers: std::sync::Mutex<std::collections::VecDeque<Result<Vec<String>, Unanswered>>>,
    asked: std::sync::Mutex<Vec<(String, Questions)>>,
    /// How long each answer takes.
    delay: Duration,
}

impl Scripted {
    fn answering(rounds: &[&[&str]]) -> Arc<Self> {
        Self::with(
            rounds
                .iter()
                .map(|round| Ok(round.iter().map(|answer| answer.to_string()).collect())),
        )
    }

    fn with(answers: impl IntoIterator<Item = Result<Vec<String>, Unanswered>>) -> Arc<Self> {
        Arc::new(Self {
            answers: std::sync::Mutex::new(answers.into_iter().collect()),
            ..Self::default()
        })
    }

    fn asked(&self) -> Vec<(String, Questions)> {
        self.asked.lock().unwrap().clone()
    }
}

#[async_trait::async_trait]
impl Asker for Scripted {
    async fn ask(&self, remote: &str, questions: Questions) -> Result<Vec<String>, Unanswered> {
        self.asked
            .lock()
            .unwrap()
            .push((remote.to_string(), questions));
        tokio::time::sleep(self.delay).await;
        let next = self.answers.lock().unwrap().pop_front();
        next.unwrap_or(Err(Unanswered::Cancelled))
    }
}

fn with_codes(codes: &[&str]) -> Options {
    Options {
        codes: codes.iter().map(|code| code.to_string()).collect(),
        ..Options::default()
    }
}

#[test]
fn a_password_then_two_codes_asks_the_person_each_round_and_transfers_ask_no_more() {
    let mut fixture = Fixture::start(with_codes(&["111111", "222222"]));
    let asker = Scripted::answering(&[&["111111"], &["222222"]]);
    fixture.asker = Some(asker.clone());
    let sftp = fixture.open_at("/data");
    fs::write(fixture.server.real("/data/a"), b"abc").unwrap();
    assert_eq!(list(&sftp, "").len(), 1);

    let asked = asker.asked();
    assert_eq!(asked.len(), 2, "one question a round");
    assert_eq!(asked[0].0, "box");
    assert_eq!(asked[0].1.instruction, "Open your authenticator.");
    assert_eq!(
        asked[0].1.prompts,
        [Question {
            text: "Code 1: ".to_string(),
            echo: false
        }]
    );
    assert_eq!(asked[1].1.prompts[0].text, "Code 2: ");
    assert_eq!(fixture.server.log(), ["password", "code"]);

    // A transfer opens its channel on the same connection: no second code.
    let transfer = sftp.for_role(Role::Transfer);
    let reader = run(transfer.open_read("a")).unwrap();
    assert_eq!(&run(reader.read(0..3)).unwrap()[..], b"abc");
    assert_eq!(asker.asked().len(), 2);
    assert_eq!(fixture.server.connections(), 1);
}

#[test]
fn a_key_taken_in_part_carries_on_with_a_code() {
    let key = keys::user(1);
    let mut fixture = Fixture::start(Options {
        password: None,
        keys: vec![key.public_key().clone()],
        ..with_codes(&["424242"])
    });
    let path = fixture.key_file("id_plain", &keys::openssh(&key));
    let asker = Scripted::answering(&[&["424242"]]);
    fixture.asker = Some(asker.clone());

    fixture
        .open(
            Auth::Key {
                path,
                passphrase: None,
            },
            None,
        )
        .expect("a key, then a code");
    assert_eq!(asker.asked().len(), 1);
}

#[test]
fn a_code_nobody_can_answer_needs_a_sign_in() {
    let mut fixture = Fixture::start(with_codes(&["111111"]));

    let nobody = fixture.open(password(), None).err().unwrap();
    assert_eq!(nobody.kind, ErrorKind::RemoteSignInNeeded);
    assert!(nobody.message.contains("Sign in"), "{}", nobody.message);

    // Quiet work never asks, even with someone to ask.
    let asker = Scripted::answering(&[&["111111"]]);
    fixture.asker = Some(asker.clone());
    let quiet = run(quietly(Sftp::open_with(
        fixture.target(password(), None),
        fixture.settings(),
        fixture.host_keys.clone(),
        fixture.asker.clone(),
    )))
    .err()
    .unwrap();
    assert_eq!(quiet.kind, ErrorKind::RemoteSignInNeeded);
    assert!(asker.asked().is_empty());

    // A cancel, a wrong code and no answer in time.
    fixture.asker = Some(Scripted::with([Err(Unanswered::Cancelled)]));
    let cancelled = fixture.open(password(), None).err().unwrap();
    assert_eq!(cancelled.kind, ErrorKind::RemoteSignInNeeded);
    assert!(
        cancelled.message.contains("cancelled"),
        "{}",
        cancelled.message
    );

    fixture.asker = Some(Scripted::answering(&[&["000000"]]));
    let wrong = fixture.open(password(), None).err().unwrap();
    assert_eq!(wrong.kind, ErrorKind::RemoteLoginRefused);

    fixture.asker = Some(Scripted::with([Err(Unanswered::TimedOut)]));
    let late = fixture.open(password(), None).err().unwrap();
    assert_eq!(late.kind, ErrorKind::RemoteSignInNeeded);
    assert!(late.message.contains("in time"), "{}", late.message);
}

#[test]
fn a_server_that_hung_up_while_the_person_was_asked_needs_a_sign_in() {
    let mut fixture = Fixture::start(with_codes(&["111111"]));
    let asker = Arc::new(Scripted {
        answers: std::sync::Mutex::new([Ok(vec!["111111".to_string()])].into()),
        delay: Duration::from_millis(500),
        ..Scripted::default()
    });
    fixture.asker = Some(asker.clone());

    let started = std::time::Instant::now();
    let error = std::thread::scope(|scope| {
        scope.spawn(|| {
            assert!(eventually(|| !asker.asked().is_empty()));
            fixture.server.hang_up();
        });
        fixture.open(password(), None).err().unwrap()
    });

    assert_eq!(error.kind, ErrorKind::RemoteSignInNeeded);
    assert!(
        error.message.contains("stopped waiting"),
        "{}",
        error.message
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "without waiting for the answer"
    );
}

/// A jump host that takes `key` and forwards connections on.
fn jump_server(options: Options) -> Server {
    run(Server::start(Options {
        forwards: true,
        host_seed: 201,
        ..options
    }))
}

#[test]
fn a_listing_and_a_copy_go_through_a_jump_host_logged_into_once() {
    let key = keys::user(5);
    let jump = jump_server(Options {
        password: None,
        keys: vec![key.public_key().clone()],
        ..Options::default()
    });
    let mut fixture = Fixture::start(Options::default());
    let key_file = fixture.key_file("id_jump", &keys::openssh(&key));
    fixture.through_trusted(&jump, Some(&key_file));
    fs::create_dir_all(fixture.server.real("/data")).unwrap();
    fs::write(fixture.server.real("/data/a"), b"abc").unwrap();

    let browse = fixture
        .open(password(), Some("/data"))
        .expect("through the jump host");
    assert_eq!(list(&browse, "").len(), 1);
    let transfer = browse.for_role(Role::Transfer);
    let reader = run(transfer.open_read("a")).unwrap();
    assert_eq!(&run(reader.read(0..3)).unwrap()[..], b"abc");
    run(async {
        let mut writer = transfer.open_write("b", true).await.unwrap();
        writer.write(Bytes::from_static(b"up")).await.unwrap();
        writer.close().await.unwrap();
    });
    assert_eq!(fs::read(fixture.server.real("/data/b")).unwrap(), b"up");

    assert_eq!(jump.connections(), 1, "both roles share one login to it");
    let forwarded = format!("forward 127.0.0.1:{}", fixture.server.port);
    assert_eq!(
        jump.log().iter().filter(|line| **line == forwarded).count(),
        2,
        "{:?}",
        jump.log()
    );
    assert_eq!(fixture.server.connections(), 2);
    assert_eq!(fixture.server.log(), ["password", "password"]);
}

#[test]
fn each_new_key_on_the_way_is_held_for_trust_in_turn() {
    let key = keys::user(5);
    let jump = jump_server(Options {
        password: None,
        keys: vec![key.public_key().clone()],
        ..Options::default()
    });
    let mut fixture = Fixture::start_unknown(Options::default());
    let key_file = fixture.key_file("id_jump", &keys::openssh(&key));
    fixture.through = vec![fixture.jump_settings(&jump, Some(&key_file))];

    let first = fixture
        .open(password(), None)
        .err()
        .expect("the jump host's key first");
    assert_eq!(first.kind, ErrorKind::RemoteHostKeyUnknown);
    let pending = fixture.host_keys.pending("box").expect("held");
    assert_eq!(pending.port, jump.port);
    assert_eq!(pending.fingerprint, fingerprint(&jump.host_key));
    assert!(jump.log().is_empty(), "no login before its key is trusted");
    fixture
        .host_keys
        .trust("box", &pending.fingerprint)
        .unwrap();

    let second = fixture
        .open(password(), None)
        .err()
        .expect("then the server's");
    assert_eq!(second.kind, ErrorKind::RemoteHostKeyUnknown);
    let pending = fixture.host_keys.pending("box").expect("held");
    assert_eq!(pending.port, fixture.server.port);
    assert_eq!(pending.fingerprint, fingerprint(&fixture.server.host_key));
    fixture
        .host_keys
        .trust("box", &pending.fingerprint)
        .unwrap();

    fixture.open(password(), None).expect("both trusted");
    assert_eq!(fixture.server.log(), ["password"]);
}

#[test]
fn a_jump_host_that_wants_a_password_or_a_code_is_refused_plainly() {
    let key = keys::user(5);
    let mut fixture = Fixture::start(Options::default());
    let key_file = fixture.key_file("id_jump", &keys::openssh(&key));

    let password_only = jump_server(Options::default());
    fixture.through_trusted(&password_only, Some(&key_file));
    let error = fixture.open(password(), None).err().unwrap();
    assert_eq!(error.kind, ErrorKind::RemoteLoginRefused);
    assert!(
        error.message.contains("The jump host tester@127.0.0.1"),
        "{}",
        error.message
    );
    assert!(error.message.contains("keys only"), "{}", error.message);

    let with_a_code = jump_server(Options {
        password: None,
        keys: vec![key.public_key().clone()],
        codes: vec!["111111".to_string()],
        ..Options::default()
    });
    fixture.through_trusted(&with_a_code, Some(&key_file));
    fixture.asker = Some(Scripted::answering(&[&["111111"]]));
    let error = fixture.open(password(), None).err().unwrap();
    assert_eq!(error.kind, ErrorKind::RemoteLoginRefused);
    assert!(error.message.contains("keys only"), "{}", error.message);
    assert!(
        fixture.server.log().is_empty(),
        "the server itself wasn't reached"
    );
}

#[test]
fn a_proxy_command_carries_the_connection_and_its_complaint_is_shown() {
    let mut fixture = Fixture::start(Options::default());
    fixture.proxy = Some(Proxy::Command(
        "bash -c 'exec 3<>/dev/tcp/%h/%p; cat <&3 & exec cat >&3'".to_string(),
    ));
    let sftp = fixture.open_at("/data");
    fs::write(fixture.server.real("/data/a"), b"abc").unwrap();
    assert_eq!(list(&sftp, "").len(), 1);
    let transfer = sftp.for_role(Role::Transfer);
    let reader = run(transfer.open_read("a")).unwrap();
    assert_eq!(&run(reader.read(0..3)).unwrap()[..], b"abc");
    assert_eq!(fixture.server.connections(), 2);

    fixture.proxy = Some(Proxy::Command(
        "echo 'no route to %h' >&2; exit 1".to_string(),
    ));
    let error = fixture.open(password(), None).err().unwrap();
    assert_eq!(error.kind, ErrorKind::RemoteUnreachable);
    assert!(
        error
            .message
            .contains("Its ProxyCommand said: no route to 127.0.0.1"),
        "{}",
        error.message
    );
}

#[test]
fn a_search_follows_links_only_when_asked_and_never_round_a_loop() {
    use std::os::unix::fs::symlink;

    use crate::provider::At;
    use crate::remote::{RemoteRef, Remotes};
    use crate::search::fixtures::search_remote_at;
    use crate::search::{Scope, SearchOptions};

    let fixture = Fixture::start(Options::default());
    let sftp: Arc<dyn Provider> = Arc::new(fixture.open_at("/data"));
    let real = |path: &str| fixture.server.real(path);
    fs::create_dir_all(real("/data/tree/sub")).unwrap();
    fs::create_dir_all(real("/data/outside")).unwrap();
    fs::write(real("/data/tree/a-needle.txt"), "x").unwrap();
    fs::write(real("/data/tree/sub/b-needle.txt"), "x").unwrap();
    fs::write(real("/data/outside/c-needle.txt"), "x").unwrap();
    // A link back up the tree, one out of it, and one there back to itself.
    symlink("..", real("/data/tree/sub/up")).unwrap();
    symlink("../outside", real("/data/tree/out")).unwrap();
    symlink("../outside", real("/data/outside/again")).unwrap();
    let remotes = Remotes::default();
    let found = |follow_symlinks: bool| {
        let start = At::on(
            sftp.clone(),
            RemoteRef {
                remote: "box".to_string(),
                inner: "tree".to_string(),
            },
            &remotes,
        );
        let options = SearchOptions {
            match_scope: Scope::Name,
            follow_symlinks,
            ..SearchOptions::default()
        };
        let mut paths = search_remote_at(&start, "remote://box/tree", "needle", options)
            .unwrap()
            .results
            .into_iter()
            .map(|hit| hit.path)
            .collect::<Vec<_>>();
        paths.sort();
        paths
    };

    assert_eq!(
        found(false),
        [
            "remote://box/tree/a-needle.txt",
            "remote://box/tree/sub/b-needle.txt"
        ]
    );
    assert_eq!(
        found(true),
        [
            "remote://box/tree/a-needle.txt",
            "remote://box/tree/out/c-needle.txt",
            "remote://box/tree/sub/b-needle.txt"
        ]
    );
}
