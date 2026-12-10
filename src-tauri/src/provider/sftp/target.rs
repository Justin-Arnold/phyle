//! Where an SFTP remote connects and how it signs in: the saved remote's own
//! fields, completed by what `ssh -G` says the user's SSH settings give for
//! that host, so a host alias, `IdentityAgent` and the rest of
//! `~/.ssh/config` apply as they would to `ssh`.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use crate::error::{Error, ErrorKind, Result};
use crate::paths;
use crate::remote::{remote_root_uri, RemoteConfig};

/// How long `ssh -G` may take to print the settings.
const SSH_G_LIMIT: Duration = Duration::from_secs(3);

/// The most jump hosts on the way to one server.
pub const MOST_HOPS: usize = 5;

/// How a remote signs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Auth {
    /// As `ssh` would: the agent's keys and the key files the SSH settings
    /// name.
    Ssh,
    /// A password; `None` when the saved one isn't available, such as with
    /// the keyring locked.
    Password(Option<String>),
    /// A key file, with its passphrase when it's encrypted. A `.pub` file
    /// names a key the agent holds.
    Key {
        path: PathBuf,
        passphrase: Option<String>,
    },
    /// One key the agent holds, by its SHA256 fingerprint.
    Agent { fingerprint: String },
}

/// A saved SFTP remote, as far as connecting goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub remote: String,
    pub name: String,
    /// The server as saved, which may be a host alias from `~/.ssh/config`.
    pub host: String,
    /// The port, when the remote sets one.
    pub port: Option<u16>,
    /// The user, when the remote sets one.
    pub user: Option<String>,
    pub auth: Auth,
    /// The folder the remote is rooted at, as saved.
    pub root: Option<String>,
}

impl Target {
    pub fn of(config: &RemoteConfig) -> Result<Self> {
        let option = |name: &str| {
            config
                .options
                .get(name)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };
        let refuse = |message: String| {
            Error::new(ErrorKind::RemoteConfig, message).at(remote_root_uri(&config.id))
        };

        let endpoint = option("endpoint")
            .or_else(|| option("host"))
            .ok_or_else(|| refuse("The SFTP server isn't set.".to_string()))?;
        let address = parse_endpoint(&endpoint).map_err(refuse)?;
        let port = match option("port") {
            Some(port) => Some(parse_port(&port).map_err(refuse)?),
            None => address.port,
        };
        let user = option("user")
            .or_else(|| option("username"))
            .or(address.user);

        // A password option that's present but empty is one the keyring
        // couldn't give back; it never turns into a key login.
        let password = config
            .options
            .get("password")
            .map(|value| Some(value.clone()).filter(|value| !value.is_empty()));
        let auth = match option("auth").as_deref() {
            Some("ssh") => Auth::Ssh,
            Some("password") => Auth::Password(password.flatten()),
            Some("key") => key_auth(option("key"), option("passphrase")).map_err(refuse)?,
            Some("agent") => Auth::Agent {
                fingerprint: option("identity")
                    .ok_or_else(|| refuse("No SSH agent key is chosen.".to_string()))?,
            },
            Some(other) => return Err(refuse(format!("Unknown sign-in method: {other}."))),
            None => match (password, option("key")) {
                (Some(password), _) => Auth::Password(password),
                (None, Some(key)) => key_auth(Some(key), option("passphrase")).map_err(refuse)?,
                (None, None) => Auth::Ssh,
            },
        };

        Ok(Self {
            remote: config.id.clone(),
            name: config.name.clone(),
            host: address.host,
            port,
            user,
            auth,
            root: config.root.clone().filter(|root| !root.trim().is_empty()),
        })
    }
}

fn key_auth(key: Option<String>, passphrase: Option<String>) -> std::result::Result<Auth, String> {
    let key = key.ok_or_else(|| "No key file is chosen.".to_string())?;
    let path = paths::expand(&key).map_err(|error| error.message)?;
    Ok(Auth::Key { path, passphrase })
}

/// A server address as the endpoint gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    pub host: String,
    pub port: Option<u16>,
    pub user: Option<String>,
}

/// Reads `ssh://user@host:port`, `host:port`, `[::1]:2222`, a bare IPv6
/// address or a plain host. A path after the address is ignored.
pub fn parse_endpoint(endpoint: &str) -> std::result::Result<Address, String> {
    let mut rest = endpoint.trim();
    for scheme in ["ssh://", "sftp://"] {
        if rest.len() >= scheme.len() && rest[..scheme.len()].eq_ignore_ascii_case(scheme) {
            rest = &rest[scheme.len()..];
            break;
        }
    }
    if let Some((address, _path)) = rest.split_once('/') {
        rest = address;
    }

    let (user, rest) = match rest.rsplit_once('@') {
        Some((user, rest)) if !user.is_empty() => (Some(user.to_string()), rest),
        _ => (None, rest),
    };

    let (host, port) = if let Some(bracketed) = rest.strip_prefix('[') {
        let (host, after) = bracketed
            .split_once(']')
            .ok_or_else(|| format!("The server address '{endpoint}' isn't valid."))?;
        let port = match after.strip_prefix(':') {
            Some(port) => Some(parse_port(port)?),
            None if after.is_empty() => None,
            None => return Err(format!("The server address '{endpoint}' isn't valid.")),
        };
        (host.to_string(), port)
    } else if rest.matches(':').count() == 1 {
        let (host, port) = rest.split_once(':').unwrap_or((rest, ""));
        (host.to_string(), Some(parse_port(port)?))
    } else {
        (rest.to_string(), None)
    };

    if host.is_empty() {
        return Err("The SFTP server isn't set.".to_string());
    }

    Ok(Address { host, port, user })
}

fn parse_port(port: &str) -> std::result::Result<u16, String> {
    match port.trim().parse::<u16>() {
        Ok(port) if port > 0 => Ok(port),
        _ => Err(format!("'{}' isn't a port number.", port.trim())),
    }
}

/// Which agent the SSH settings name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Agent {
    /// No agent (`IdentityAgent none`).
    None,
    /// The one in `SSH_AUTH_SOCK`.
    Env,
    Socket(PathBuf),
}

impl Agent {
    /// The agent's socket, if there is one.
    pub fn socket(&self) -> Option<PathBuf> {
        match self {
            Agent::None => None,
            Agent::Env => std::env::var_os("SSH_AUTH_SOCK")
                .filter(|socket| !socket.is_empty())
                .map(PathBuf::from),
            Agent::Socket(path) => Some(path.clone()),
        }
    }
}

/// What `StrictHostKeyChecking` says to do with a key not on record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strict {
    /// Refuse it.
    Yes,
    /// Record it without asking.
    AcceptNew,
    /// Record it without asking (and, for `ssh`, accept a changed key too,
    /// which Phyle never does).
    No,
    /// Ask.
    Ask,
}

/// How the user's SSH settings reach a host other than straight over TCP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proxy {
    /// `ProxyJump`: through these hosts in turn.
    Jump(Vec<Hop>),
    /// `ProxyJump` as written, when it couldn't be read.
    Unreadable(String),
    /// `ProxyCommand`: a command whose input and output are the connection,
    /// its `%` tokens not filled in yet.
    Command(String),
}

/// One host of a `ProxyJump`: `[user@]host[:port]`, or the same as an
/// `ssh://` address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hop {
    pub user: Option<String>,
    pub host: String,
    pub port: Option<u16>,
}

impl Hop {
    /// The hop `text` names, if it's one.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let text = text.strip_prefix("ssh://").unwrap_or(text);
        let text = text.strip_suffix('/').unwrap_or(text);
        let (user, rest) = match text.rsplit_once('@') {
            Some((user, rest)) if !user.is_empty() => (Some(user.to_string()), rest),
            Some(_) => return None,
            None => (None, text),
        };
        let (host, port) = match rest.strip_prefix('[') {
            Some(bracketed) => {
                let (host, after) = bracketed.split_once(']')?;
                match after {
                    "" => (host, None),
                    _ => (host, Some(after.strip_prefix(':')?)),
                }
            }
            None => match rest.split_once(':') {
                Some((host, port)) if !port.contains(':') => (host, Some(port)),
                // A bare IPv6 address has no port.
                Some(_) => (rest, None),
                None => (rest, None),
            },
        };
        if host.is_empty() || host.chars().any(char::is_whitespace) {
            return None;
        }
        let port = match port {
            Some(port) => Some(port.parse().ok().filter(|port| *port > 0)?),
            None => None,
        };
        Some(Self {
            user,
            host: host.to_string(),
            port,
        })
    }
}

/// What the user's SSH settings give for one host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// The name the host was asked for by, before `HostName`: `%n` in a
    /// `ProxyCommand`.
    pub host: String,
    pub hostname: String,
    pub user: String,
    pub port: u16,
    pub connect_timeout: Option<Duration>,
    pub alive_interval: Option<Duration>,
    pub identity_files: Vec<PathBuf>,
    pub identities_only: bool,
    pub agent: Agent,
    pub user_known_hosts: Vec<PathBuf>,
    pub global_known_hosts: Vec<PathBuf>,
    pub strict: Strict,
    pub host_key_alias: Option<String>,
    pub hash_known_hosts: bool,
    /// How the host is reached, if not straight over TCP. Once the jumps
    /// are followed (see [`follow`]), only a `ProxyCommand` is left here.
    pub proxy: Option<Proxy>,
    /// The jump hosts on the way, in the order they're reached, each with
    /// its own settings: filled in by [`follow`].
    pub through: Vec<Settings>,
}

impl Settings {
    /// ssh's own defaults for `host`, for when `ssh -G` can't run.
    pub fn defaults(host: &str) -> Self {
        let home = paths::home().unwrap_or_default();
        let ssh = home.join(".ssh");
        Self {
            host: host.to_string(),
            hostname: host.to_string(),
            user: std::env::var("USER").unwrap_or_default(),
            port: 22,
            connect_timeout: None,
            alive_interval: None,
            identity_files: [
                "id_rsa",
                "id_ecdsa",
                "id_ecdsa_sk",
                "id_ed25519",
                "id_ed25519_sk",
            ]
            .iter()
            .map(|name| ssh.join(name))
            .collect(),
            identities_only: false,
            agent: Agent::Env,
            user_known_hosts: vec![ssh.join("known_hosts"), ssh.join("known_hosts2")],
            global_known_hosts: vec![
                PathBuf::from("/etc/ssh/ssh_known_hosts"),
                PathBuf::from("/etc/ssh/ssh_known_hosts2"),
            ],
            strict: Strict::Ask,
            host_key_alias: None,
            hash_known_hosts: false,
            proxy: None,
            through: Vec::new(),
        }
    }

    /// The host as a person would say it: `user@host`, its port when not 22.
    pub fn who(&self) -> String {
        if self.port == 22 {
            format!("{}@{}", self.user, self.hostname)
        } else {
            format!("{}@{}:{}", self.user, self.hostname, self.port)
        }
    }

    /// The name the server's key is recorded under in `known_hosts`.
    pub fn known_hosts_name(&self) -> String {
        let host = self.host_key_alias.as_deref().unwrap_or(&self.hostname);
        if self.port == 22 {
            host.to_string()
        } else {
            format!("[{host}]:{}", self.port)
        }
    }

    /// Every `known_hosts` file to read: the user's, then the system's.
    pub fn known_hosts_files(&self) -> Vec<PathBuf> {
        self.user_known_hosts
            .iter()
            .chain(&self.global_known_hosts)
            .cloned()
            .collect()
    }
}

/// The settings `ssh -G` prints, read over ssh's defaults for `host`.
/// `home` expands a leading `~/`.
pub fn parse_ssh_g(output: &str, host: &str, home: &Path) -> Settings {
    let mut settings = Settings::defaults(host);
    let mut identity_files = Vec::new();
    let expand = |value: &str| match value.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None if value == "~" => home.to_path_buf(),
        None => PathBuf::from(value),
    };
    let seconds = |value: &str| {
        value
            .parse::<u64>()
            .ok()
            .filter(|seconds| *seconds > 0)
            .map(Duration::from_secs)
    };
    let yes = |value: &str| matches!(value, "yes" | "true");

    for line in output.lines() {
        let Some((key, value)) = line.trim().split_once(' ') else {
            continue;
        };
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            "hostname" => settings.hostname = value.to_string(),
            "user" => settings.user = value.to_string(),
            "port" => {
                if let Ok(port) = value.parse() {
                    settings.port = port;
                }
            }
            "connecttimeout" => settings.connect_timeout = seconds(value),
            "serveraliveinterval" => settings.alive_interval = seconds(value),
            "identityfile" => identity_files.push(expand(value)),
            "identitiesonly" => settings.identities_only = yes(value),
            "identityagent" => {
                settings.agent = match value {
                    "none" => Agent::None,
                    "SSH_AUTH_SOCK" | "$SSH_AUTH_SOCK" => Agent::Env,
                    path => Agent::Socket(expand(path)),
                }
            }
            "userknownhostsfile" => {
                settings.user_known_hosts = value.split_whitespace().map(expand).collect()
            }
            "globalknownhostsfile" => {
                settings.global_known_hosts = value.split_whitespace().map(expand).collect()
            }
            "stricthostkeychecking" => {
                settings.strict = match value {
                    "yes" | "true" => Strict::Yes,
                    "accept-new" => Strict::AcceptNew,
                    "no" | "false" | "off" => Strict::No,
                    _ => Strict::Ask,
                }
            }
            "hostkeyalias" if value != "none" => settings.host_key_alias = Some(value.to_string()),
            "hashknownhosts" => settings.hash_known_hosts = yes(value),
            // `ssh` takes whichever of the two comes first in the config,
            // and `ssh -G` prints only that one.
            "proxyjump" if value != "none" => {
                let hops: Option<Vec<Hop>> = value.split(',').map(Hop::parse).collect();
                settings.proxy = Some(match hops {
                    Some(hops) if !hops.is_empty() => Proxy::Jump(hops),
                    _ => Proxy::Unreadable(value.to_string()),
                });
            }
            "proxycommand" if value != "none" => {
                settings.proxy = Some(Proxy::Command(value.to_string()))
            }
            _ => {}
        }
    }

    if !identity_files.is_empty() {
        settings.identity_files = identity_files;
    }
    settings
}

/// The user's SSH settings for `target`, from `ssh -G`. Fields the remote
/// sets are passed on ssh's command line, so they win over the config as
/// they would for `ssh`. Without `ssh`, its defaults are used.
pub async fn settings(target: &Target) -> Result<Settings> {
    read(
        &target.host,
        target.user.as_deref(),
        target.port,
        &target.remote,
    )
    .await
}

/// The user's SSH settings for the jump host `hop` on the way to `target`,
/// from `ssh -G` as for the server.
pub async fn hop_settings(target: &Target, hop: Hop) -> Result<Settings> {
    read(&hop.host, hop.user.as_deref(), hop.port, &target.remote).await
}

/// The settings `ssh -G` gives `host`, with `user` and `port` over its
/// config, for the remote `remote`.
async fn read(host: &str, user: Option<&str>, port: Option<u16>, remote: &str) -> Result<Settings> {
    let mut command = tokio::process::Command::new("ssh");
    command.arg("-G");
    if let Some(port) = port {
        command.arg("-p").arg(port.to_string());
    }
    if let Some(user) = user {
        command.arg("-l").arg(user);
    }
    command
        .arg("--")
        .arg(host)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let output = match tokio::time::timeout(SSH_G_LIMIT, command.output()).await {
        Ok(Ok(output)) => output,
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(asked_over(Settings::defaults(host), user, port));
        }
        Ok(Err(error)) => return Err(settings_error(host, remote, &error.to_string())),
        Err(_) => return Err(settings_error(host, remote, "ssh -G didn't answer.")),
    };

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = stderr
            .lines()
            .find(|line| !line.trim().is_empty() && !line.contains("Pseudo-terminal"))
            .unwrap_or("ssh -G failed.");
        return Err(settings_error(host, remote, reason.trim()));
    }

    let home = paths::home().unwrap_or_default();
    Ok(parse_ssh_g(
        &String::from_utf8_lossy(&output.stdout),
        host,
        &home,
    ))
}

/// `settings` with the `user` and `port` asked for put over them.
fn asked_over(mut settings: Settings, user: Option<&str>, port: Option<u16>) -> Settings {
    if let Some(port) = port {
        settings.port = port;
    }
    if let Some(user) = user {
        settings.user = user.to_string();
    }
    settings
}

fn settings_error(host: &str, remote: &str, reason: &str) -> Error {
    Error::new(
        ErrorKind::RemoteConfig,
        format!("Your SSH settings for {host} couldn't be read: {reason}"),
    )
    .at(remote_root_uri(remote))
}

/// `settings` with the jump hosts its `ProxyJump` names filled in, each
/// with its own settings from `read`, as `ssh` follows them: a jump host's
/// own `ProxyJump` or `ProxyCommand` counts only for the first one, which
/// is reached through it; the hosts after it are reached from the one
/// before.
pub async fn follow<F, Fut>(mut settings: Settings, read: F) -> Result<Settings>
where
    F: Fn(Hop) -> Fut,
    Fut: std::future::Future<Output = Result<Settings>>,
{
    let jumps = match settings.proxy.take() {
        Some(Proxy::Jump(hops)) => hops,
        Some(Proxy::Unreadable(value)) => {
            return Err(Error::new(
                ErrorKind::RemoteConfig,
                format!(
                "Your SSH settings reach {} through ProxyJump {value}, which Phyle couldn't read.",
                settings.host
            ),
            ))
        }
        other => {
            settings.proxy = other;
            return Ok(settings);
        }
    };

    let place = |host: &Settings| (host.user.clone(), host.hostname.clone(), host.port);
    let mut through: Vec<Settings> = Vec::new();
    let mut next = Some(jumps);
    while let Some(jumps) = next.take() {
        let mut read_in = Vec::with_capacity(jumps.len());
        for hop in jumps {
            read_in.push(read(hop).await?);
        }
        for (index, host) in read_in.iter_mut().enumerate() {
            match host.proxy.take() {
                Some(Proxy::Jump(inner)) if index == 0 => next = Some(inner),
                Some(Proxy::Command(command)) if index == 0 => {
                    host.proxy = Some(Proxy::Command(command))
                }
                Some(Proxy::Unreadable(value)) if index == 0 => {
                    return Err(Error::new(
                        ErrorKind::RemoteConfig,
                        format!(
                            "Your SSH settings reach the jump host {} through ProxyJump {value}, which Phyle couldn't read.",
                            host.host
                        ),
                    ))
                }
                // The hosts after the first are reached from the one before.
                _ => {}
            }
            host.through.clear();
        }
        through.splice(0..0, read_in);

        if through.len() > MOST_HOPS {
            return Err(Error::new(
                ErrorKind::RemoteConfig,
                format!(
                    "Your SSH settings reach {} through more than {MOST_HOPS} jump hosts, more than Phyle follows.",
                    settings.host
                ),
            ));
        }
        let mut seen = vec![place(&settings)];
        for host in &through {
            if seen.contains(&place(host)) {
                return Err(Error::new(
                    ErrorKind::RemoteConfig,
                    format!(
                        "Your SSH settings reach {} through {} more than once, which goes round in a loop. Check its ProxyJump.",
                        settings.host, host.host
                    ),
                ));
            }
            seen.push(place(host));
        }
    }
    settings.through = through;
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn config(options: &[(&str, &str)]) -> RemoteConfig {
        RemoteConfig {
            id: "s".to_string(),
            name: "S".to_string(),
            scheme: "sftp".to_string(),
            root: None,
            options: options
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect::<HashMap<_, _>>(),
        }
    }

    fn address(host: &str, port: Option<u16>, user: Option<&str>) -> Address {
        Address {
            host: host.to_string(),
            port,
            user: user.map(str::to_string),
        }
    }

    #[test]
    fn endpoints_give_their_host_port_and_user() {
        assert_eq!(parse_endpoint("ssh://h").unwrap(), address("h", None, None));
        assert_eq!(
            parse_endpoint("SFTP://h:2222/srv").unwrap(),
            address("h", Some(2222), None)
        );
        assert_eq!(
            parse_endpoint("me@h:22").unwrap(),
            address("h", Some(22), Some("me"))
        );
        assert_eq!(
            parse_endpoint("[::1]:2222").unwrap(),
            address("::1", Some(2222), None)
        );
        assert_eq!(
            parse_endpoint("ssh://[fd07::1]").unwrap(),
            address("fd07::1", None, None)
        );
        assert_eq!(
            parse_endpoint("fd07::1").unwrap(),
            address("fd07::1", None, None)
        );
        assert!(parse_endpoint("h:port").is_err());
        assert!(parse_endpoint("h:0").is_err());
        assert!(parse_endpoint("ssh://").is_err());
        assert!(parse_endpoint("[::1").is_err());
    }

    #[test]
    fn a_port_option_wins_over_the_endpoint_s() {
        let target =
            Target::of(&config(&[("endpoint", "ssh://h:2222"), ("port", "2200")])).unwrap();
        assert_eq!(target.port, Some(2200));
        let target = Target::of(&config(&[("endpoint", "ssh://h:2222")])).unwrap();
        assert_eq!(target.port, Some(2222));
        assert!(Target::of(&config(&[("endpoint", "h"), ("port", "x")])).is_err());
    }

    #[test]
    fn saved_remotes_without_a_method_pick_it_from_their_fields() {
        let key = Target::of(&config(&[("endpoint", "h"), ("key", "/k/id")])).unwrap();
        assert_eq!(
            key.auth,
            Auth::Key {
                path: PathBuf::from("/k/id"),
                passphrase: None
            }
        );

        let password = Target::of(&config(&[("endpoint", "h"), ("password", "p")])).unwrap();
        assert_eq!(password.auth, Auth::Password(Some("p".to_string())));

        let ssh = Target::of(&config(&[("endpoint", "h"), ("user", "me")])).unwrap();
        assert_eq!(ssh.auth, Auth::Ssh);
        assert_eq!(ssh.user.as_deref(), Some("me"));
    }

    #[test]
    fn a_password_the_keyring_couldnt_give_back_never_becomes_a_key_login() {
        let target = Target::of(&config(&[
            ("endpoint", "h"),
            ("password", ""),
            ("key", "/k/id"),
        ]))
        .unwrap();
        assert_eq!(target.auth, Auth::Password(None));

        let target = Target::of(&config(&[("endpoint", "h"), ("auth", "password")])).unwrap();
        assert_eq!(target.auth, Auth::Password(None));
    }

    #[test]
    fn the_method_comes_from_auth_when_its_set() {
        let agent = Target::of(&config(&[
            ("endpoint", "h"),
            ("auth", "agent"),
            ("identity", "SHA256:abc"),
            ("password", "ignored"),
        ]))
        .unwrap();
        assert_eq!(
            agent.auth,
            Auth::Agent {
                fingerprint: "SHA256:abc".to_string()
            }
        );

        let key = Target::of(&config(&[
            ("endpoint", "h"),
            ("auth", "key"),
            ("key", "/k/id"),
            ("passphrase", "secret"),
        ]))
        .unwrap();
        assert_eq!(
            key.auth,
            Auth::Key {
                path: PathBuf::from("/k/id"),
                passphrase: Some("secret".to_string())
            }
        );

        for broken in [
            config(&[("endpoint", "h"), ("auth", "agent")]),
            config(&[("endpoint", "h"), ("auth", "key")]),
            config(&[("endpoint", "h"), ("auth", "sometimes")]),
            config(&[("user", "me")]),
        ] {
            let error = Target::of(&broken).expect_err("refused");
            assert_eq!(error.kind, ErrorKind::RemoteConfig);
            assert_eq!(error.path.as_deref(), Some("remote://s/"));
        }
    }

    /// `ssh -G 10.0.0.152` on the desktop, cut down.
    const SSH_G: &str = "\
user justin
hostname 10.0.0.152
port 22
identitiesonly no
stricthostkeychecking ask
serveraliveinterval 0
connecttimeout none
identityagent /home/justin/.1password/agent.sock
identityfile ~/.ssh/id_rsa
identityfile ~/.ssh/id_ed25519
globalknownhostsfile /etc/ssh/ssh_known_hosts /etc/ssh/ssh_known_hosts2
userknownhostsfile /home/justin/.ssh/known_hosts
hashknownhosts no
";

    #[test]
    fn ssh_g_output_gives_the_settings() {
        let settings = parse_ssh_g(SSH_G, "agents", Path::new("/home/justin"));
        assert_eq!(settings.hostname, "10.0.0.152");
        assert_eq!(settings.user, "justin");
        assert_eq!(settings.port, 22);
        assert_eq!(settings.connect_timeout, None);
        assert_eq!(settings.alive_interval, None);
        assert_eq!(
            settings.identity_files,
            [
                PathBuf::from("/home/justin/.ssh/id_rsa"),
                PathBuf::from("/home/justin/.ssh/id_ed25519")
            ]
        );
        assert!(!settings.identities_only);
        assert_eq!(
            settings.agent,
            Agent::Socket(PathBuf::from("/home/justin/.1password/agent.sock"))
        );
        assert_eq!(
            settings.known_hosts_files(),
            [
                PathBuf::from("/home/justin/.ssh/known_hosts"),
                PathBuf::from("/etc/ssh/ssh_known_hosts"),
                PathBuf::from("/etc/ssh/ssh_known_hosts2"),
            ]
        );
        assert_eq!(settings.strict, Strict::Ask);
        assert_eq!(settings.proxy, None);
        assert_eq!(settings.known_hosts_name(), "10.0.0.152");
    }

    #[test]
    fn ssh_g_options_that_change_the_connection_are_read() {
        let settings = parse_ssh_g(
            "hostname h\nport 2222\nidentitiesonly yes\nidentityagent none\n\
             stricthostkeychecking true\nhostkeyalias box\nhashknownhosts yes\n\
             connecttimeout 5\nserveraliveinterval 15\nproxyjump bastion\n",
            "h",
            Path::new("/home/me"),
        );
        assert!(settings.identities_only);
        assert_eq!(settings.agent, Agent::None);
        assert_eq!(settings.strict, Strict::Yes);
        assert!(settings.hash_known_hosts);
        assert_eq!(settings.connect_timeout, Some(Duration::from_secs(5)));
        assert_eq!(settings.alive_interval, Some(Duration::from_secs(15)));
        assert_eq!(
            settings.proxy,
            Some(Proxy::Jump(vec![Hop {
                user: None,
                host: "bastion".to_string(),
                port: None
            }]))
        );
        assert_eq!(settings.known_hosts_name(), "[box]:2222");

        let settings = parse_ssh_g(
            "stricthostkeychecking accept-new\nidentityagent SSH_AUTH_SOCK\n",
            "h",
            Path::new("/"),
        );
        assert_eq!(settings.strict, Strict::AcceptNew);
        assert_eq!(settings.agent, Agent::Env);
        assert_eq!(
            parse_ssh_g("stricthostkeychecking false\n", "h", Path::new("/")).strict,
            Strict::No
        );
    }

    #[test]
    fn without_ssh_the_remote_s_own_port_and_user_still_count() {
        let target = Target::of(&config(&[("endpoint", "h:2200"), ("user", "me")])).unwrap();
        let settings = asked_over(Settings::defaults("h"), target.user.as_deref(), target.port);
        assert_eq!(settings.port, 2200);
        assert_eq!(settings.user, "me");
        assert_eq!(settings.hostname, "h");
        assert_eq!(settings.strict, Strict::Ask);
    }

    fn hop(user: Option<&str>, host: &str, port: Option<u16>) -> Hop {
        Hop {
            user: user.map(str::to_string),
            host: host.to_string(),
            port,
        }
    }

    #[test]
    fn proxy_jump_hosts_are_read_as_ssh_writes_them() {
        assert_eq!(Hop::parse("bastion"), Some(hop(None, "bastion", None)));
        assert_eq!(
            Hop::parse("me@bastion:2200"),
            Some(hop(Some("me"), "bastion", Some(2200)))
        );
        assert_eq!(
            Hop::parse("ssh://me@[::1]:2200/"),
            Some(hop(Some("me"), "::1", Some(2200)))
        );
        assert_eq!(Hop::parse("fe80::1"), Some(hop(None, "fe80::1", None)));
        assert_eq!(Hop::parse("[::1]"), Some(hop(None, "::1", None)));
        assert_eq!(Hop::parse("a:0"), None);
        assert_eq!(Hop::parse("a:port"), None);
        assert_eq!(Hop::parse("@a"), None);
        assert_eq!(Hop::parse(""), None);

        let jumps = parse_ssh_g("proxyjump u@a:2200,b\n", "h", Path::new("/"));
        assert_eq!(
            jumps.proxy,
            Some(Proxy::Jump(vec![
                hop(Some("u"), "a", Some(2200)),
                hop(None, "b", None)
            ]))
        );
        let command = parse_ssh_g("proxycommand nc %h %p\n", "h", Path::new("/"));
        assert_eq!(command.proxy, Some(Proxy::Command("nc %h %p".to_string())));
        let broken = parse_ssh_g("proxyjump a,,b\n", "h", Path::new("/"));
        assert_eq!(broken.proxy, Some(Proxy::Unreadable("a,,b".to_string())));
        assert_eq!(
            parse_ssh_g("proxyjump none\n", "h", Path::new("/")).proxy,
            None
        );
    }

    /// Settings as `ssh -G` would give `host` with `config`'s lines for it.
    fn reading(config: &HashMap<&str, &str>, hop: Hop) -> Result<Settings> {
        let mut settings = parse_ssh_g(
            config.get(hop.host.as_str()).copied().unwrap_or(""),
            &hop.host,
            Path::new("/"),
        );
        settings.user = hop.user.unwrap_or_else(|| "me".to_string());
        settings.port = hop.port.unwrap_or(settings.port);
        Ok(settings)
    }

    async fn followed(config: &HashMap<&str, &str>, server: &str) -> Result<Vec<String>> {
        let settings = reading(config, hop(None, server, None))?;
        let settings = follow(settings, |hop| async move { reading(config, hop) }).await?;
        Ok(settings
            .through
            .iter()
            .map(|host| match &host.proxy {
                Some(Proxy::Command(command)) => format!("{} (via {command})", host.who()),
                _ => host.who(),
            })
            .collect())
    }

    #[tokio::test]
    async fn a_jump_hosts_own_jump_comes_first_and_later_hosts_own_settings_dont_count() {
        let config = HashMap::from([
            ("server", "proxyjump ops@b:2200,c\n"),
            // The first jump host is reached as its own settings say.
            ("b", "proxyjump a\n"),
            // A later one is reached from the host before, whatever it says.
            ("c", "proxyjump elsewhere\n"),
        ]);
        assert_eq!(
            followed(&config, "server").await.unwrap(),
            ["me@a", "ops@b:2200", "me@c"]
        );

        let config = HashMap::from([
            ("server", "proxyjump b\n"),
            ("b", "proxycommand nc -X 5 -x socks:1080 %h %p\n"),
        ]);
        assert_eq!(
            followed(&config, "server").await.unwrap(),
            ["me@b (via nc -X 5 -x socks:1080 %h %p)"]
        );

        let direct = HashMap::from([("server", "proxycommand nc %h %p\n")]);
        assert!(followed(&direct, "server").await.unwrap().is_empty());
        let settings = follow(
            reading(&direct, hop(None, "server", None)).unwrap(),
            |hop| {
                let direct = direct.clone();
                async move { reading(&direct, hop) }
            },
        )
        .await
        .unwrap();
        assert_eq!(settings.proxy, Some(Proxy::Command("nc %h %p".to_string())));
    }

    #[tokio::test]
    async fn jumps_that_go_round_or_too_far_are_refused() {
        let itself = HashMap::from([("server", "proxyjump b\n"), ("b", "proxyjump b\n")]);
        let error = followed(&itself, "server").await.unwrap_err();
        assert_eq!(error.kind, ErrorKind::RemoteConfig);
        assert!(error.message.contains("loop"), "{}", error.message);

        let back = HashMap::from([("server", "proxyjump b\n"), ("b", "proxyjump server\n")]);
        assert!(followed(&back, "server")
            .await
            .unwrap_err()
            .message
            .contains("loop"));

        let far = HashMap::from([
            ("server", "proxyjump h6\n"),
            ("h6", "proxyjump h5\n"),
            ("h5", "proxyjump h4\n"),
            ("h4", "proxyjump h3\n"),
            ("h3", "proxyjump h2\n"),
            ("h2", "proxyjump h1\n"),
        ]);
        let error = followed(&far, "server").await.unwrap_err();
        assert!(error.message.contains("more than 5"), "{}", error.message);

        let unreadable = HashMap::from([("server", "proxyjump b\n"), ("b", "proxyjump a,,c\n")]);
        assert!(followed(&unreadable, "server")
            .await
            .unwrap_err()
            .message
            .contains("couldn't read"));
    }
}
