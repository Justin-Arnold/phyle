//! Connecting to an SFTP server: the way there (TCP, a `ProxyCommand`, or
//! jump hosts), the server's key checked against `known_hosts`, the login
//! the remote chose, and the SFTP channels opened on the connection.

use std::borrow::Cow;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, AuthResult, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::agent::client::AgentClient;
use russh::keys::{self, Algorithm, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{MethodKind, Preferred};
use russh_sftp::client::rawsession::Limits;
use russh_sftp::client::RawSftpSession;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite};
use tokio::net::{TcpStream, UnixStream};
use tokio::process::{Child, Command};
use tokio::time::{timeout, Instant};

use super::known_hosts::{self, fingerprint, Found, HostKey, HostKeys, Pending};
use super::target::{Auth, Proxy, Settings, Strict, Target};
use crate::error::{Error, ErrorKind, Result};
use crate::provider::prompt::{may_ask, Asker, Question, Questions, Unanswered};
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

/// What an SSH connection runs over.
trait Duplex: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Duplex for T {}

/// What a connection reaches its server through: the jump hosts, logged
/// in, and the `ProxyCommand` under the first. Kept as long as a
/// connection through it is.
pub struct Way {
    /// Each jump host's connection, in the order they're reached.
    hops: Vec<Connection>,
    _command: Option<Proxied>,
}

impl Way {
    /// Whether the last jump host's connection has closed, so the way must
    /// be made again.
    pub fn is_closed(&self) -> bool {
        self.hops.last().is_none_or(Connection::is_closed)
    }
}

/// A running `ProxyCommand`, stopped when dropped.
struct Proxied {
    _child: Child,
    /// The end of what it wrote to its error output, for a failure.
    said: Arc<Mutex<String>>,
    /// What reads its error output, until it ends.
    reading: Option<tokio::task::JoinHandle<()>>,
}

impl Proxied {
    /// The last line it wrote to its error output, once it's done writing
    /// or a moment has passed.
    async fn last_said(&mut self) -> String {
        if let Some(reading) = self.reading.take() {
            let _ = timeout(Duration::from_secs(1), reading).await;
        }
        let said = self
            .said
            .lock()
            .map(|said| said.clone())
            .unwrap_or_default();
        said.lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("")
            .trim()
            .to_string()
    }
}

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

/// A connection, logged in.
pub struct Connected {
    pub connection: Connection,
    /// Whether the login asked the person anything, such as a code.
    pub asked: bool,
    /// What the connection runs through, if not straight over TCP.
    pub way: Option<Arc<Way>>,
}

/// Connects to the server `settings` name for `target`, through `way`'s
/// jump hosts if it has any, and logs in, asking `asker` what the server
/// asks beyond the saved sign-in, unless the work is quiet (see
/// [`may_ask`]).
pub async fn connect(
    target: &Target,
    settings: Arc<Settings>,
    host_keys: Arc<HostKeys>,
    asker: Option<Arc<dyn Asker>>,
    way: Option<Arc<Way>>,
) -> Result<Connected> {
    let uri = remote_root_uri(&target.remote);
    let server = format!("{}:{}", settings.hostname, settings.port);
    let through = way.as_ref().and_then(|way| way.hops.last());
    let (mut connection, proxied) =
        reach_and_greet(&settings, through, &target.remote, host_keys).await?;

    let login_limit = if signs_through_agent(&target.auth) {
        AGENT_LOGIN_LIMIT
    } else {
        LOGIN_LIMIT
    };
    let asking = Asking::new(&target.remote, asker.filter(|_| may_ask()), login_limit);
    match asking
        .within(login(&mut connection, target, &settings, &asking))
        .await
    {
        Some(result) => result.map_err(|error| error.at(&uri))?,
        None => {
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

    let way = match proxied {
        Some(command) => Some(Arc::new(Way {
            hops: Vec::new(),
            _command: Some(command),
        })),
        None => way,
    };
    Ok(Connected {
        connection,
        asked: asking.asked.load(Ordering::Relaxed),
        way,
    })
}

/// Connects to each jump host `settings` goes through in turn, each from
/// the one before, and logs in with what the user's SSH settings offer it:
/// keys and the agent, never a password or a code.
pub async fn jump(target: &Target, settings: &Settings, host_keys: Arc<HostKeys>) -> Result<Way> {
    let uri = remote_root_uri(&target.remote);
    let mut hops: Vec<Connection> = Vec::with_capacity(settings.through.len());
    let mut command = None;
    for hop in &settings.through {
        let (mut connection, proxied) =
            reach_and_greet(hop, hops.last(), &target.remote, host_keys.clone()).await?;
        if proxied.is_some() {
            command = proxied;
        }
        let who = hop.who();
        let asking = Asking::new(&target.remote, None, AGENT_LOGIN_LIMIT);
        let failed = |error: Error| match error.kind {
            ErrorKind::RemoteLoginRefused | ErrorKind::RemoteSignInNeeded => refused(format!(
                "The jump host {who} didn't let Phyle in with the keys your SSH settings offer it. \
                 Phyle signs in to jump hosts with keys only, not passwords or codes."
            )),
            _ => error,
        };
        match asking
            .within(login_as_ssh(&mut connection, hop, &asking, &who))
            .await
        {
            Some(Ok(())) => {}
            Some(Err(error)) => return Err(failed(error).at(&uri)),
            None => {
                return Err(Error::new(
                    ErrorKind::TimedOut,
                    format!(
                        "The login to the jump host {who} didn't finish within {} seconds.",
                        AGENT_LOGIN_LIMIT.as_secs()
                    ),
                )
                .at(&uri))
            }
        }
        hops.push(connection);
    }
    Ok(Way {
        hops,
        _command: command,
    })
}

/// Reaches the host `settings` name and checks its key: from `through`,
/// the jump host before it, over its `ProxyCommand`, or straight over TCP.
async fn reach_and_greet(
    settings: &Settings,
    through: Option<&Connection>,
    remote: &str,
    host_keys: Arc<HostKeys>,
) -> Result<(Connection, Option<Proxied>)> {
    let uri = remote_root_uri(remote);
    let limit = settings.connect_timeout.unwrap_or(CONNECT_LIMIT);
    let server = format!("{}:{}", settings.hostname, settings.port);
    let refusal = Arc::new(Mutex::new(None));
    let client = Client {
        remote: remote.to_string(),
        settings: Arc::new(settings.clone()),
        host_keys,
        refusal: refusal.clone(),
    };
    let config = Arc::new(client_config(settings));

    let mut proxied = None;
    let greeting = async {
        let stream = reach(settings, through, &server, &mut proxied).await?;
        Ok::<_, Error>(client::connect_stream(config, stream, client).await)
    };
    let failed = match timeout(limit, greeting).await {
        Ok(Ok(Ok(connection))) => return Ok((connection, proxied)),
        Ok(Ok(Err(failed))) => failed,
        Ok(Err(error)) => return Err(error.at(&uri)),
        Err(_) => {
            return Err(Error::new(
                ErrorKind::RemoteUnreachable,
                format!("{server} didn't answer within {} seconds.", limit.as_secs()),
            )
            .at(uri))
        }
    };
    if let Some(refused) = refusal.lock().ok().and_then(|mut refusal| refusal.take()) {
        return Err(refused.at(&uri));
    }
    let mut message = format!("The connection to {server} failed: {failed}");
    if let Some(command) = proxied.as_mut() {
        let said = command.last_said().await;
        if !said.is_empty() {
            message.push_str(&format!(" Its ProxyCommand said: {said}"));
        }
    }
    Err(Error::new(ErrorKind::RemoteUnreachable, message).at(uri))
}

/// The stream to the host `settings` name, as [`reach_and_greet`] says.
async fn reach(
    settings: &Settings,
    through: Option<&Connection>,
    server: &str,
    proxied: &mut Option<Proxied>,
) -> Result<Box<dyn Duplex>> {
    if let Some(hop) = through {
        let channel = hop
            .channel_open_direct_tcpip(
                settings.hostname.clone(),
                u32::from(settings.port),
                "127.0.0.1",
                0,
            )
            .await
            .map_err(|error| {
                Error::new(
                    ErrorKind::RemoteUnreachable,
                    format!("The jump host before {server} couldn't reach it: {error}"),
                )
            })?;
        return Ok(Box::new(channel.into_stream()));
    }
    match &settings.proxy {
        Some(Proxy::Command(command)) => {
            let (stream, running) = run_command(command, settings)?;
            *proxied = Some(running);
            Ok(stream)
        }
        Some(Proxy::Jump(_) | Proxy::Unreadable(_)) => Err(Error::new(
            ErrorKind::Unsupported,
            format!("The jumps to {server} weren't followed."),
        )),
        None => {
            let stream = TcpStream::connect((settings.hostname.as_str(), settings.port))
                .await
                .map_err(|error| {
                    Error::new(
                        ErrorKind::RemoteUnreachable,
                        format!("Couldn't reach {server}: {error}"),
                    )
                })?;
            let _ = stream.set_nodelay(true);
            Ok(Box::new(stream))
        }
    }
}

/// How much of a `ProxyCommand`'s error output is kept.
const MOST_SAID: usize = 4096;

/// Starts `command`, a `ProxyCommand`, with `sh`, as `ssh` does: its output
/// and input are the connection.
fn run_command(command: &str, settings: &Settings) -> Result<(Box<dyn Duplex>, Proxied)> {
    let command = fill_in(command, settings)?;
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(&command)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| {
            Error::new(
                ErrorKind::RemoteUnreachable,
                format!(
                    "The ProxyCommand for {} couldn't start: {error}",
                    settings.host
                ),
            )
        })?;
    let (Some(input), Some(output), Some(mut errors)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return Err(Error::new(
            ErrorKind::RemoteUnreachable,
            "The ProxyCommand's input and output couldn't be opened.",
        ));
    };
    let said = Arc::new(Mutex::new(String::new()));
    let saying = said.clone();
    let reading = tokio::spawn(async move {
        let mut buffer = [0u8; 1024];
        while let Ok(read) = errors.read(&mut buffer).await {
            if read == 0 {
                break;
            }
            if let Ok(mut said) = saying.lock() {
                said.push_str(&String::from_utf8_lossy(&buffer[..read]));
                if said.len() > MOST_SAID {
                    let cut = said.len() - MOST_SAID;
                    let cut = (cut..said.len())
                        .find(|at| said.is_char_boundary(*at))
                        .unwrap_or(0);
                    said.drain(..cut);
                }
            }
        }
    });
    Ok((
        Box::new(tokio::io::join(output, input)),
        Proxied {
            _child: child,
            said,
            reading: Some(reading),
        },
    ))
}

/// `command` with its `%` tokens filled in for the host `settings` name,
/// as `ssh` fills them: `%h` the host name, `%p` the port, `%r` the user,
/// `%n` the name it was asked for by, `%%` a `%`.
fn fill_in(command: &str, settings: &Settings) -> Result<String> {
    let unsafe_value = |value: &str| {
        !value.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '@' | '[' | ']')
        })
    };
    let refused = |message: String| Error::new(ErrorKind::RemoteConfig, message);
    let mut filled = String::with_capacity(command.len());
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        if c != '%' {
            filled.push(c);
            continue;
        }
        let value = match chars.next() {
            Some('%') => "%".to_string(),
            Some('h') => settings.hostname.clone(),
            Some('p') => settings.port.to_string(),
            Some('r') => settings.user.clone(),
            Some('n') => settings.host.clone(),
            Some(other) => {
                return Err(refused(format!(
                    "The ProxyCommand for {} uses %{other}, which Phyle can't fill in.",
                    settings.host
                )))
            }
            None => {
                return Err(refused(format!(
                    "The ProxyCommand for {} ends in a lone %.",
                    settings.host
                )))
            }
        };
        if unsafe_value(&value) && value != "%" {
            return Err(refused(format!(
                "{value} has characters Phyle won't put in a ProxyCommand."
            )));
        }
        filled.push_str(&value);
    }
    Ok(filled)
}

/// The most rounds of questions one login answers.
const MOST_ROUNDS: usize = 8;

/// Who answers what a server asks during one login, and the login's clock,
/// which stops while the person is asked.
struct Asking {
    remote: String,
    asker: Option<Arc<dyn Asker>>,
    limit: Duration,
    clock: Mutex<Clock>,
    asked: AtomicBool,
}

struct Clock {
    started: Instant,
    /// The time spent asking, done with.
    waited: Duration,
    /// When the asking going on started.
    asking_since: Option<Instant>,
}

impl Asking {
    fn new(remote: &str, asker: Option<Arc<dyn Asker>>, limit: Duration) -> Self {
        Self {
            remote: remote.to_string(),
            asker,
            limit,
            clock: Mutex::new(Clock {
                started: Instant::now(),
                waited: Duration::ZERO,
                asking_since: None,
            }),
            asked: AtomicBool::new(false),
        }
    }

    /// The login's time left, and whether the person is being asked.
    fn left(&self) -> (Duration, bool) {
        let clock = self
            .clock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let now = Instant::now();
        let asking = clock.asking_since.map(|since| now - since);
        let spent = (now - clock.started)
            .saturating_sub(clock.waited)
            .saturating_sub(asking.unwrap_or_default());
        (self.limit.saturating_sub(spent), asking.is_some())
    }

    fn pause(&self, paused: bool) {
        let mut clock = self
            .clock
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if paused {
            clock.asking_since = Some(Instant::now());
        } else if let Some(since) = clock.asking_since.take() {
            clock.waited += since.elapsed();
        }
    }

    /// `work`, unless the login's time runs out first, not counting the time
    /// spent asking the person.
    async fn within<T>(&self, work: impl std::future::Future<Output = T>) -> Option<T> {
        tokio::pin!(work);
        loop {
            let (left, asking) = self.left();
            if left.is_zero() && !asking {
                return None;
            }
            let wait = if asking { Duration::from_secs(1) } else { left };
            tokio::select! {
                done = &mut work => return Some(done),
                () = tokio::time::sleep(wait) => {}
            }
        }
    }

    /// The person's answers to `questions`.
    async fn answers(&self, questions: Questions, who: &str) -> Result<Vec<String>> {
        let Some(asker) = &self.asker else {
            return Err(sign_in_needed(format!(
                "{who}'s server asks for more to sign in, such as a code. Choose Sign in… to answer it."
            )));
        };
        self.pause(true);
        self.asked.store(true, Ordering::Relaxed);
        let answered = asker.ask(&self.remote, questions).await;
        self.pause(false);
        match answered {
            Ok(answers) => Ok(answers),
            Err(Unanswered::Cancelled) => Err(sign_in_needed(format!(
                "Signing in to {who} was cancelled."
            ))),
            Err(Unanswered::TimedOut) => Err(sign_in_needed(format!(
                "Nobody answered {who}'s server in time."
            ))),
        }
    }
}

fn sign_in_needed(message: String) -> Error {
    Error::new(ErrorKind::RemoteSignInNeeded, message)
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

/// Logs in as the remote's method says, then answers what the server asks
/// besides, if it does.
async fn login(
    connection: &mut Connection,
    target: &Target,
    settings: &Settings,
    asking: &Asking,
) -> Result<()> {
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
                    remaining_methods,
                    partial_success: true,
                } => after_partial(connection, user, &remaining_methods, asking, &who).await,
                AuthResult::Failure {
                    remaining_methods, ..
                } if remaining_methods.contains(&MethodKind::KeyboardInteractive) => {
                    keyboard_interactive(connection, user, Some(password), asking, &who).await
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
                    Took::Yes => Ok(()),
                    Took::Partly(remaining) => {
                        after_partial(connection, user, &remaining, asking, &who).await
                    }
                    Took::No { .. } => Err(refused(format!(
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
            match sign_with_key(connection, user, key).await? {
                Took::Yes => Ok(()),
                Took::Partly(remaining) => {
                    after_partial(connection, user, &remaining, asking, &who).await
                }
                Took::No { .. } => Err(refused(format!(
                    "The server refused the key {} for {who}.",
                    path.display()
                ))),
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
                Took::Yes => Ok(()),
                Took::Partly(remaining) => {
                    after_partial(connection, user, &remaining, asking, &who).await
                }
                Took::No { .. } => Err(refused(format!(
                    "The server refused the chosen agent key ({wanted}) for {who}."
                ))),
            }
        }
        Auth::Ssh => login_as_ssh(connection, settings, asking, &who).await,
    }
}

/// Carries on a login the server took in part, a key or a password, and
/// wants more for, such as a code.
async fn after_partial(
    connection: &mut Connection,
    user: &str,
    remaining: &russh::MethodSet,
    asking: &Asking,
    who: &str,
) -> Result<()> {
    if remaining.contains(&MethodKind::KeyboardInteractive) {
        return keyboard_interactive(connection, user, None, asking, who).await;
    }
    let methods: Vec<&str> = remaining.iter().map(<&str>::from).collect();
    Err(refused(format!(
        "{who}'s server took the sign-in but wants another kind too ({}), which Phyle can't give.",
        methods.join(", ")
    )))
}

/// Answers the rounds of questions a server asks by `keyboard-interactive`:
/// the saved `password`, while it hasn't been given, to a round asking one
/// hidden thing, and the person, through `asking`, to anything else.
async fn keyboard_interactive(
    connection: &mut Connection,
    user: &str,
    password: Option<&str>,
    asking: &Asking,
    who: &str,
) -> Result<()> {
    let mut password = password;
    let mut reply = connection
        .authenticate_keyboard_interactive_start(user, None::<String>)
        .await
        .map_err(lost)?;
    for _ in 0..MOST_ROUNDS {
        reply = match reply {
            KeyboardInteractiveAuthResponse::Success => return Ok(()),
            KeyboardInteractiveAuthResponse::Failure {
                remaining_methods,
                partial_success: true,
            } if remaining_methods.contains(&MethodKind::KeyboardInteractive) => {
                // Taken so far; the server asks for more in a new exchange.
                password = None;
                connection
                    .authenticate_keyboard_interactive_start(user, None::<String>)
                    .await
                    .map_err(lost)?
            }
            KeyboardInteractiveAuthResponse::Failure { .. } => break,
            KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                let mut asked = false;
                let answers = match (password, prompts.as_slice()) {
                    (_, []) => Vec::new(),
                    (Some(saved), [prompt]) if !prompt.echo => {
                        password = None;
                        vec![saved.to_string()]
                    }
                    _ => {
                        asked = true;
                        let questions = Questions {
                            name,
                            instruction: instructions,
                            prompts: prompts
                                .into_iter()
                                .map(|prompt| Question {
                                    text: prompt.prompt,
                                    echo: prompt.echo,
                                })
                                .collect(),
                        };
                        asking.answers(questions, who).await?
                    }
                };
                connection
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(|error| {
                        if asked {
                            // A server waits so long for a login, then hangs up.
                            sign_in_needed(format!("{who}'s server stopped waiting for an answer."))
                        } else {
                            lost(error)
                        }
                    })?
            }
        };
    }
    Err(refused(format!(
        "The server refused the sign-in for {who}."
    )))
}

/// How the server took a key.
enum Took {
    Yes,
    /// Taken, and the server wants more besides, by one of these methods.
    Partly(russh::MethodSet),
    /// Refused; `more_keys` says whether the server still takes keys.
    No {
        more_keys: bool,
    },
}

impl Took {
    fn of(result: AuthResult) -> Self {
        match result {
            AuthResult::Success => Self::Yes,
            AuthResult::Failure {
                remaining_methods,
                partial_success: true,
            } => Self::Partly(remaining_methods),
            AuthResult::Failure {
                remaining_methods, ..
            } => Self::No {
                more_keys: remaining_methods.contains(&MethodKind::PublicKey),
            },
        }
    }
}

/// Tries `key` from a file.
async fn sign_with_key(
    connection: &mut Connection,
    user: &str,
    key: keys::PrivateKey,
) -> Result<Took> {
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
    Ok(Took::of(result))
}

/// Tries `key` through the agent.
async fn sign_with_agent(
    connection: &mut Connection,
    user: &str,
    agent: &mut AgentClient<UnixStream>,
    key: PublicKey,
) -> Result<Took> {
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
        Ok(result) => Ok(Took::of(result)),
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
async fn login_as_ssh(
    connection: &mut Connection,
    settings: &Settings,
    asking: &Asking,
    who: &str,
) -> Result<()> {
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
            Took::Yes => return Ok(()),
            Took::Partly(remaining) => {
                return after_partial(connection, user, &remaining, asking, who).await
            }
            Took::No { more_keys: true } => {}
            Took::No { more_keys: false } => break,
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

    #[test]
    fn a_proxy_command_gets_the_host_port_and_user_filled_in() {
        let mut settings = Settings::defaults("agents");
        settings.hostname = "10.0.0.5".to_string();
        settings.port = 2200;
        settings.user = "me".to_string();
        assert_eq!(
            fill_in("ssh -W %h:%p -l %r bastion # %n %%", &settings).unwrap(),
            "ssh -W 10.0.0.5:2200 -l me bastion # agents %"
        );
        let unknown = fill_in("connect %C", &settings).unwrap_err();
        assert_eq!(unknown.kind, ErrorKind::RemoteConfig);
        assert!(unknown.message.contains("%C"), "{}", unknown.message);
        assert!(fill_in("nc %h %", &settings).is_err());

        settings.hostname = "h; rm -rf ~".to_string();
        let unsafe_host = fill_in("nc %h %p", &settings).unwrap_err();
        assert!(
            unsafe_host.message.contains("won't put"),
            "{}",
            unsafe_host.message
        );
        assert_eq!(fill_in("echo 100%%", &settings).unwrap(), "echo 100%");
    }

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

    #[tokio::test(start_paused = true)]
    async fn a_logins_time_stops_while_the_person_is_asked() {
        let limit = Duration::from_secs(30);
        let asking = Asking::new("box", None, limit);
        assert!(
            asking
                .within(tokio::time::sleep(Duration::from_secs(31)))
                .await
                .is_none(),
            "the limit holds"
        );

        let asking = Asking::new("box", None, limit);
        let login = async {
            tokio::time::sleep(Duration::from_secs(10)).await;
            asking.pause(true);
            // The person takes a minute to find the code.
            tokio::time::sleep(Duration::from_secs(60)).await;
            asking.pause(false);
            tokio::time::sleep(Duration::from_secs(15)).await;
        };
        assert!(
            asking.within(login).await.is_some(),
            "25 seconds of login, besides a minute asking"
        );

        let asking = Asking::new("box", None, limit);
        let login = async {
            asking.pause(true);
            tokio::time::sleep(Duration::from_secs(60)).await;
            asking.pause(false);
            tokio::time::sleep(Duration::from_secs(31)).await;
        };
        assert!(
            asking.within(login).await.is_none(),
            "and counts again after"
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
