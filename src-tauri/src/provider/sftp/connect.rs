//! Connecting to an SFTP server: the TCP connection, the server's key
//! checked against `known_hosts`, the login the remote chose, and the SFTP
//! channels opened on the connection.

use std::borrow::Cow;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::agent::client::AgentClient;
use russh::keys::{self, Algorithm, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{MethodKind, Preferred};
use russh_sftp::client::rawsession::Limits;
use russh_sftp::client::RawSftpSession;
use tokio::net::{TcpStream, UnixStream};
use tokio::time::timeout;

use super::known_hosts::{self, fingerprint, Found, HostKey, HostKeys, Pending};
use super::target::{Auth, Settings, Strict, Target};
use crate::error::{Error, ErrorKind, Result};
use crate::remote::remote_root_uri;

/// How long reaching the server and the key exchange may take, unless the
/// SSH settings give a `ConnectTimeout`.
const CONNECT_LIMIT: Duration = Duration::from_secs(15);

/// How long a login may take.
const LOGIN_LIMIT: Duration = Duration::from_secs(30);

/// How long a login that signs through the agent may take: 1Password may
/// be waiting for the user to approve.
const AGENT_LOGIN_LIMIT: Duration = Duration::from_secs(120);

/// How long one SFTP request may wait for its answer.
pub const REQUEST_LIMIT: u64 = 30;

/// How often an idle connection is checked when the SSH settings don't say.
const KEEPALIVE: Duration = Duration::from_secs(30);

/// The SSH channel window. russh's 2 MiB window was what made it the slowest
/// client in the Phase 3 spike.
const WINDOW: u32 = 32 * 1024 * 1024;

/// The largest SSH packet. russh warns above a TCP packet's 65,535 bytes.
const PACKET: u32 = 65_535;

/// The largest read or write asked of a server that doesn't say: every
/// server must take 32 KiB.
const DEFAULT_IO: u64 = 32 * 1024;

/// The largest read or write asked of any server: what OpenSSH allows, and
/// leaves a reply inside russh-sftp's 256 KiB packet.
const MOST_IO: u64 = 255 * 1024;

/// A live SSH connection.
pub type Connection = Handle<Client>;

/// Checks the server's key for the connection being made.
pub struct Client {
    remote: String,
    settings: Arc<Settings>,
    host_keys: Arc<HostKeys>,
    /// Why the server's key was refused, for the caller to report.
    refusal: Arc<Mutex<Option<Error>>>,
}

impl Client {
    fn refuse(&self, error: Error) {
        if let Ok(mut refusal) = self.refusal.lock() {
            *refusal = Some(error);
        }
    }

    fn uri(&self) -> String {
        remote_root_uri(&self.remote)
    }

    /// Whether `key` may be used, after checking it against the files and
    /// recording or holding it as `StrictHostKeyChecking` says.
    fn judge(&self, key: &PublicKey) -> bool {
        let name = self.settings.known_hosts_name();
        let shown = HostKey {
            host: self
                .settings
                .host_key_alias
                .clone()
                .unwrap_or_else(|| self.settings.hostname.clone()),
            port: self.settings.port,
            algorithm: key.algorithm().as_str().to_string(),
            fingerprint: fingerprint(key),
        };

        match known_hosts::check(&self.settings.known_hosts_files(), &name, key) {
            Found::Known => true,
            Found::Revoked { file, line } => {
                self.refuse(
                    Error::new(
                        ErrorKind::RemoteHostKeyChanged,
                        format!(
                            "{}'s key ({}) is marked revoked in {}, line {line}, so Phyle won't connect.",
                            shown.host,
                            shown.fingerprint,
                            file.display()
                        ),
                    )
                    .at(self.uri()),
                );
                false
            }
            Found::Changed { file, line } => {
                self.refuse(
                    Error::new(
                        ErrorKind::RemoteHostKeyChanged,
                        format!(
                            "{}'s key has changed since it was recorded in {}, line {line}. Its key is now {}. \
                             This can mean someone is intercepting the connection. If the server was reinstalled, \
                             remove the old key with `ssh-keygen -R '{name}'`, then connect again.",
                            shown.host,
                            file.display(),
                            shown.fingerprint
                        ),
                    )
                    .at(self.uri()),
                );
                false
            }
            Found::Unknown => {
                let file = self.settings.user_known_hosts.first().cloned();
                match (self.settings.strict, file) {
                    (Strict::Yes, _) => {
                        self.refuse(
                            Error::new(
                                ErrorKind::RemoteHostKeyUnknown,
                                format!(
                                    "{} isn't in your known_hosts, and your SSH settings only allow servers already there \
                                     (StrictHostKeyChecking). Its key is {}.",
                                    shown.host, shown.fingerprint
                                ),
                            )
                            .at(self.uri()),
                        );
                        false
                    }
                    (_, None) => {
                        self.refuse(
                            Error::new(
                                ErrorKind::RemoteHostKeyUnknown,
                                "Your SSH settings name no known_hosts file to record the server's key in.",
                            )
                            .at(self.uri()),
                        );
                        false
                    }
                    (Strict::AcceptNew | Strict::No, Some(file)) => {
                        match known_hosts::append(&file, &name, key, self.settings.hash_known_hosts)
                        {
                            Ok(()) => true,
                            Err(error) => {
                                self.refuse(
                                    Error::new(
                                        ErrorKind::Io,
                                        format!(
                                            "The server's key couldn't be written to {}: {error}",
                                            file.display()
                                        ),
                                    )
                                    .at(self.uri()),
                                );
                                false
                            }
                        }
                    }
                    (Strict::Ask, Some(file)) => {
                        self.host_keys.hold(Pending {
                            remote: self.remote.clone(),
                            shown: shown.clone(),
                            name,
                            key: key.clone(),
                            file,
                            hashed: self.settings.hash_known_hosts,
                        });
                        self.refuse(
                            Error::new(
                                ErrorKind::RemoteHostKeyUnknown,
                                format!(
                                    "Phyle hasn't connected to {} before. Its {} key is {}.",
                                    shown.host, shown.algorithm, shown.fingerprint
                                ),
                            )
                            .at(self.uri()),
                        );
                        false
                    }
                }
            }
        }
    }
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_key: &PublicKeyOrCertificate,
    ) -> std::result::Result<bool, Self::Error> {
        Ok(self.judge(&server_key.public_key()))
    }
}

/// Connects to the server `settings` name for `target` and logs in.
pub async fn connect(
    target: &Target,
    settings: Arc<Settings>,
    host_keys: Arc<HostKeys>,
) -> Result<Connection> {
    let uri = remote_root_uri(&target.remote);
    if let Some(proxy) = &settings.proxy {
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!(
                "Your SSH settings reach {} through a proxy ({proxy}), which Phyle can't follow yet.",
                target.host
            ),
        )
        .at(uri));
    }

    let refusal = Arc::new(Mutex::new(None));
    let client = Client {
        remote: target.remote.clone(),
        settings: settings.clone(),
        host_keys,
        refusal: refusal.clone(),
    };
    let config = Arc::new(client_config(&settings));
    let limit = settings.connect_timeout.unwrap_or(CONNECT_LIMIT);
    let server = format!("{}:{}", settings.hostname, settings.port);

    let handshake = async {
        let stream = TcpStream::connect((settings.hostname.as_str(), settings.port))
            .await
            .map_err(|error| {
                Error::new(
                    ErrorKind::RemoteUnreachable,
                    format!("Couldn't reach {server}: {error}"),
                )
                .at(&uri)
            })?;
        let _ = stream.set_nodelay(true);
        client::connect_stream(config, stream, client)
            .await
            .map_err(|error| {
                let refused = refusal.lock().ok().and_then(|mut refusal| refusal.take());
                refused.unwrap_or_else(|| {
                    Error::new(
                        ErrorKind::RemoteUnreachable,
                        format!("The connection to {server} failed: {error}"),
                    )
                    .at(&uri)
                })
            })
    };

    let mut connection = match timeout(limit, handshake).await {
        Ok(connected) => connected?,
        Err(_) => {
            return Err(Error::new(
                ErrorKind::RemoteUnreachable,
                format!("{server} didn't answer within {} seconds.", limit.as_secs()),
            )
            .at(uri))
        }
    };

    let login_limit = if signs_through_agent(&target.auth) {
        AGENT_LOGIN_LIMIT
    } else {
        LOGIN_LIMIT
    };
    match timeout(login_limit, login(&mut connection, target, &settings)).await {
        Ok(result) => result.map_err(|error| error.at(&uri))?,
        Err(_) => {
            return Err(Error::new(
                ErrorKind::TimedOut,
                format!(
                    "The login to {server} didn't finish within {} seconds.",
                    login_limit.as_secs()
                ),
            )
            .at(uri))
        }
    }

    Ok(connection)
}

fn client_config(settings: &Settings) -> client::Config {
    let names = settings.known_hosts_name();
    let known = known_hosts::known_algorithms(&settings.known_hosts_files(), &names);
    let family = |algorithm: &Algorithm| {
        if algorithm.clone().is_rsa() {
            "rsa".to_string()
        } else {
            algorithm.as_str().to_string()
        }
    };
    let known: Vec<String> = known.iter().map(family).collect();
    let mut keys = Preferred::DEFAULT.key.to_vec();
    keys.sort_by_key(|algorithm| {
        known
            .iter()
            .position(|known| *known == family(algorithm))
            .unwrap_or(usize::MAX)
    });

    client::Config {
        window_size: WINDOW,
        maximum_packet_size: PACKET,
        nodelay: true,
        keepalive_interval: Some(settings.alive_interval.unwrap_or(KEEPALIVE)),
        keepalive_max: 3,
        inactivity_timeout: None,
        preferred: Preferred {
            key: Cow::Owned(keys),
            ..Preferred::DEFAULT
        },
        ..client::Config::default()
    }
}

fn signs_through_agent(auth: &Auth) -> bool {
    match auth {
        Auth::Ssh | Auth::Agent { .. } => true,
        Auth::Key { path, .. } => is_public_key_file(path),
        Auth::Password(_) => false,
    }
}

fn is_public_key_file(path: &Path) -> bool {
    path.extension().is_some_and(|extension| extension == "pub")
}

fn refused(message: impl Into<String>) -> Error {
    Error::new(ErrorKind::RemoteLoginRefused, message)
}

fn lost(error: russh::Error) -> Error {
    Error::new(
        ErrorKind::RemoteUnreachable,
        format!("The server closed the connection during the login: {error}"),
    )
}

/// Logs in as the remote's method says.
async fn login(connection: &mut Connection, target: &Target, settings: &Settings) -> Result<()> {
    let user = settings.user.as_str();
    let who = format!("{user}@{}", settings.hostname);

    match &target.auth {
        Auth::Password(None) => Err(refused(
            "The saved password for this server isn't available. Unlock your keyring, then try again.",
        )),
        Auth::Password(Some(password)) => {
            let result = connection
                .authenticate_password(user, password)
                .await
                .map_err(lost)?;
            match result {
                AuthResult::Success => Ok(()),
                AuthResult::Failure {
                    remaining_methods, ..
                } if remaining_methods.contains(&MethodKind::KeyboardInteractive) => {
                    keyboard_interactive(connection, user, password, &who).await
                }
                AuthResult::Failure { .. } => Err(refused(format!(
                    "The server refused the password for {who}."
                ))),
            }
        }
        Auth::Key { path, passphrase } => {
            if is_public_key_file(path) {
                let key = keys::load_public_key(path).map_err(|error| {
                    Error::new(
                        ErrorKind::RemoteConfig,
                        format!("The key file {} couldn't be read: {error}", path.display()),
                    )
                })?;
                let mut agent = agent(settings).await?;
                return match sign_with_agent(connection, user, &mut agent, key).await? {
                    Some(true) => Ok(()),
                    _ => Err(refused(format!(
                        "The server refused the key {} for {who}.",
                        path.display()
                    ))),
                };
            }

            let key = keys::load_secret_key(path, passphrase.as_deref()).map_err(|error| {
                let encrypted = matches!(error, keys::Error::KeyIsEncrypted)
                    || matches!(
                        keys::load_secret_key(path, None),
                        Err(keys::Error::KeyIsEncrypted)
                    );
                match (encrypted, passphrase) {
                    (true, None) => refused(format!(
                        "The key file {} is protected by a passphrase. Add the remote again with its passphrase.",
                        path.display()
                    )),
                    (true, Some(_)) => refused(format!(
                        "The saved passphrase doesn't open the key file {}.",
                        path.display()
                    )),
                    (false, _) => Error::new(
                        ErrorKind::RemoteConfig,
                        format!("The key file {} couldn't be read: {error}", path.display()),
                    ),
                }
            })?;
            if sign_with_key(connection, user, key).await? == Some(true) {
                Ok(())
            } else {
                Err(refused(format!(
                    "The server refused the key {} for {who}.",
                    path.display()
                )))
            }
        }
        Auth::Agent { fingerprint: wanted } => {
            let mut agent = agent(settings).await?;
            let key = agent_keys(&mut agent)
                .await?
                .into_iter()
                .find(|key| fingerprint(key) == *wanted)
                .ok_or_else(|| {
                    refused(format!(
                        "The SSH agent no longer holds the chosen key ({wanted})."
                    ))
                })?;
            match sign_with_agent(connection, user, &mut agent, key).await? {
                Some(true) => Ok(()),
                _ => Err(refused(format!(
                    "The server refused the chosen agent key ({wanted}) for {who}."
                ))),
            }
        }
        Auth::Ssh => login_as_ssh(connection, settings, &who).await,
    }
}

/// Answers keyboard-interactive prompts that ask only for the password.
async fn keyboard_interactive(
    connection: &mut Connection,
    user: &str,
    password: &str,
    who: &str,
) -> Result<()> {
    let mut reply = connection
        .authenticate_keyboard_interactive_start(user, None::<String>)
        .await
        .map_err(lost)?;
    for _ in 0..4 {
        reply = match reply {
            KeyboardInteractiveAuthResponse::Success => return Ok(()),
            KeyboardInteractiveAuthResponse::Failure { .. } => break,
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let answers = match prompts.as_slice() {
                    [] => Vec::new(),
                    [prompt] if !prompt.echo => vec![password.to_string()],
                    _ => {
                        return Err(refused(format!(
                            "The server asks {who} more than a password, such as a second-factor code, which Phyle can't answer yet."
                        )))
                    }
                };
                connection
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(lost)?
            }
        };
    }
    Err(refused(format!(
        "The server refused the password for {who}."
    )))
}

/// What a refused key means for the next: `Some(false)` when the server
/// still takes keys, `None` when it takes no more.
fn more_keys(remaining: &russh::MethodSet) -> Option<bool> {
    remaining.contains(&MethodKind::PublicKey).then_some(false)
}

/// Tries `key` from a file: `Some(true)` when the server took it, otherwise
/// as [`more_keys`].
async fn sign_with_key(
    connection: &mut Connection,
    user: &str,
    key: keys::PrivateKey,
) -> Result<Option<bool>> {
    let hash = if key.algorithm().is_rsa() {
        connection
            .best_supported_rsa_hash()
            .await
            .map_err(lost)?
            .flatten()
    } else {
        None
    };
    let result = connection
        .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
        .await
        .map_err(lost)?;
    Ok(match result {
        AuthResult::Success => Some(true),
        AuthResult::Failure {
            remaining_methods, ..
        } => more_keys(&remaining_methods),
    })
}

/// Tries `key` through the agent: `Some(true)` when the server took it,
/// otherwise as [`more_keys`].
async fn sign_with_agent(
    connection: &mut Connection,
    user: &str,
    agent: &mut AgentClient<UnixStream>,
    key: PublicKey,
) -> Result<Option<bool>> {
    let hash = if key.algorithm().is_rsa() {
        connection
            .best_supported_rsa_hash()
            .await
            .map_err(lost)?
            .flatten()
    } else {
        None
    };
    match connection
        .authenticate_publickey_with(user, key, hash, agent)
        .await
    {
        Ok(AuthResult::Success) => Ok(Some(true)),
        Ok(AuthResult::Failure {
            remaining_methods, ..
        }) => Ok(more_keys(&remaining_methods)),
        Err(error) => Err(refused(format!(
            "The SSH agent didn't sign the login: {error}. If 1Password asked, the request may have been declined."
        ))),
    }
}

/// The agent the SSH settings name.
async fn agent(settings: &Settings) -> Result<AgentClient<UnixStream>> {
    let socket = settings
        .agent
        .socket()
        .ok_or_else(|| refused("No SSH agent is set up (SSH_AUTH_SOCK or IdentityAgent)."))?;
    AgentClient::connect_uds(&socket).await.map_err(|error| {
        refused(format!(
            "The SSH agent at {} couldn't be reached: {error}",
            socket.display()
        ))
    })
}

async fn agent_keys(agent: &mut AgentClient<UnixStream>) -> Result<Vec<PublicKey>> {
    let identities = agent
        .request_identities()
        .await
        .map_err(|error| refused(format!("The SSH agent didn't list its keys: {error}")))?;
    Ok(identities
        .iter()
        .map(|identity| identity.public_key().into_owned())
        .collect())
}

/// One key to offer when logging in as `ssh` would.
#[derive(Debug, Clone, PartialEq)]
pub enum Attempt {
    Agent(PublicKey),
    File(std::path::PathBuf),
}

/// The keys `ssh` would offer, in its order: key files the agent holds, the
/// agent's other keys unless `IdentitiesOnly`, then the remaining key files.
/// `files` pairs each existing key file with its public key when known.
pub fn ssh_order(
    agent: &[PublicKey],
    files: &[(std::path::PathBuf, Option<PublicKey>)],
    identities_only: bool,
) -> Vec<Attempt> {
    let held = |public: &Option<PublicKey>| {
        public
            .as_ref()
            .is_some_and(|public| agent.iter().any(|key| key.key_data() == public.key_data()))
    };
    let mut attempts = Vec::new();
    for key in agent {
        let named = files.iter().any(|(_, public)| {
            public
                .as_ref()
                .is_some_and(|public| public.key_data() == key.key_data())
        });
        if named {
            attempts.push(Attempt::Agent(key.clone()));
        }
    }
    if !identities_only {
        for key in agent {
            if !attempts.contains(&Attempt::Agent(key.clone())) {
                attempts.push(Attempt::Agent(key.clone()));
            }
        }
    }
    for (path, public) in files {
        if !held(public) {
            attempts.push(Attempt::File(path.clone()));
        }
    }
    attempts
}

/// The key files the SSH settings name that exist, each with its public
/// key: from its `.pub` beside it, or from the file when it isn't
/// encrypted.
fn identity_files(settings: &Settings) -> Vec<(std::path::PathBuf, Option<PublicKey>)> {
    settings
        .identity_files
        .iter()
        .filter(|path| path.is_file())
        .map(|path| {
            let mut public_path = path.clone().into_os_string();
            public_path.push(".pub");
            let public = keys::load_public_key(&public_path).ok().or_else(|| {
                keys::load_secret_key(path, None)
                    .ok()
                    .map(|key| key.public_key().clone())
            });
            (path.clone(), public)
        })
        .collect()
}

/// Logs in as `ssh` would with the user's settings.
async fn login_as_ssh(connection: &mut Connection, settings: &Settings, who: &str) -> Result<()> {
    let user = settings.user.as_str();
    let mut agent = match settings.agent.socket() {
        Some(socket) => AgentClient::connect_uds(&socket).await.ok(),
        None => None,
    };
    let agent_held = match agent.as_mut() {
        Some(agent) => agent_keys(agent).await.unwrap_or_default(),
        None => Vec::new(),
    };
    let files = identity_files(settings);
    let attempts = ssh_order(&agent_held, &files, settings.identities_only);
    if attempts.is_empty() {
        return Err(refused(format!(
            "Your SSH settings have no key to offer {who}. Choose a key or a password under Sign in with."
        )));
    }

    let mut tried = 0;
    for attempt in attempts {
        let accepted = match attempt {
            Attempt::Agent(key) => match agent.as_mut() {
                Some(agent) => sign_with_agent(connection, user, agent, key).await?,
                None => continue,
            },
            Attempt::File(path) => match keys::load_secret_key(&path, None) {
                Ok(key) => sign_with_key(connection, user, key).await?,
                // An encrypted key the agent doesn't hold can't be asked for here.
                Err(_) => continue,
            },
        };
        tried += 1;
        match accepted {
            Some(true) => return Ok(()),
            Some(false) => {}
            None => break,
        }
    }

    Err(refused(format!(
        "The server refused the {tried} key{} your SSH settings offered for {who}. If the server gives up after a few tries, \
         choose the one key it takes under Sign in with.",
        if tried == 1 { "" } else { "s" }
    )))
}

/// An SFTP channel on a connection, with what the server supports.
pub struct Channel {
    pub raw: RawSftpSession,
    pub posix_rename: bool,
    /// The largest read and write to ask for.
    pub read_len: u32,
    pub write_len: u32,
}

/// Opens an SFTP channel on `connection`.
pub async fn open_channel(connection: &Connection, remote: &str) -> Result<Channel> {
    let failed = |what: &str, error: &dyn std::fmt::Display| {
        Error::new(
            ErrorKind::RemoteFailed,
            format!("The server's SFTP service couldn't be started ({what}): {error}"),
        )
        .at(remote_root_uri(remote))
    };
    let channel = connection
        .channel_open_session()
        .await
        .map_err(|error| failed("session", &error))?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|error| failed("subsystem", &error))?;

    let config = russh_sftp::client::Config {
        request_timeout_secs: REQUEST_LIMIT,
        ..russh_sftp::client::Config::default()
    };
    let mut raw = RawSftpSession::new_with_config(channel.into_stream(), config);
    let version = raw
        .init()
        .await
        .map_err(|error| failed("version", &error))?;
    let has = |name: &str| {
        version
            .extensions
            .get(name)
            .is_some_and(|value| value == "1")
    };

    let mut read_len = DEFAULT_IO;
    let mut write_len = DEFAULT_IO;
    if has("limits@openssh.com") {
        if let Ok(limits) = raw.limits().await {
            let limits = Limits::from(limits);
            read_len = limits.read_len.unwrap_or(DEFAULT_IO).clamp(1, MOST_IO);
            write_len = limits.write_len.unwrap_or(DEFAULT_IO).clamp(1, MOST_IO);
            raw.set_limits(limits);
        }
    }

    Ok(Channel {
        posix_rename: has("posix-rename@openssh.com"),
        raw,
        read_len: read_len as u32,
        write_len: write_len as u32,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn key(text: &str) -> PublicKey {
        PublicKey::from_openssh(text).unwrap()
    }

    const A: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHaYwAqerknPaUuI9896nG0aw7WnBHJ2sd+gKbefmyUZ";
    const B: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFQEJ9Q3yiPLcLovbNA7Wp6eK1bogT1yWEKnirx4kOiN";

    #[test]
    fn ssh_s_order_puts_named_keys_the_agent_holds_first() {
        let agent = [key(B), key(A)];
        let files = [
            (PathBuf::from("/k/a"), Some(key(A))),
            (PathBuf::from("/k/encrypted"), None),
        ];

        assert_eq!(
            ssh_order(&agent, &files, false),
            [
                Attempt::Agent(key(A)),
                Attempt::Agent(key(B)),
                Attempt::File(PathBuf::from("/k/encrypted")),
            ]
        );
        assert_eq!(
            ssh_order(&agent, &files, true),
            [
                Attempt::Agent(key(A)),
                Attempt::File(PathBuf::from("/k/encrypted")),
            ],
            "IdentitiesOnly leaves out the agent's other keys"
        );
        assert_eq!(
            ssh_order(&[], &files, false),
            [
                Attempt::File(PathBuf::from("/k/a")),
                Attempt::File(PathBuf::from("/k/encrypted")),
            ],
            "without an agent, the files in order"
        );
    }

    #[test]
    fn only_logins_that_can_sign_through_the_agent_get_the_long_limit() {
        assert!(signs_through_agent(&Auth::Ssh));
        assert!(signs_through_agent(&Auth::Agent {
            fingerprint: String::new()
        }));
        assert!(signs_through_agent(&Auth::Key {
            path: PathBuf::from("/k/id.pub"),
            passphrase: None
        }));
        assert!(!signs_through_agent(&Auth::Key {
            path: PathBuf::from("/k/id"),
            passphrase: None
        }));
        assert!(!signs_through_agent(&Auth::Password(None)));
    }
}
