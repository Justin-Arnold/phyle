//! What mDNS has seen, folded into one server per host: a machine that
//! advertises SMB and SSH is one row. Anything on the network can advertise,
//! so what's kept is capped and names are cut short.

use std::collections::{BTreeSet, HashMap};
use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::provider::sftp::target::Target as SftpTarget;
use crate::provider::smb::is_smb_scheme;
use crate::provider::smb::target::Target as SmbTarget;
use crate::remote::RemoteConfig;

/// The most adverts kept; more are ignored until some go.
const MAX_ADVERTS: usize = 300;
/// The most servers listed.
const MAX_SERVERS: usize = 100;
/// The longest name shown, in characters.
const NAME_MAX: usize = 64;

/// What a service is reached with.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, specta::Type,
)]
#[serde(rename_all = "camelCase")]
pub enum ServiceKind {
    Smb,
    Sftp,
}

impl ServiceKind {
    /// The kind a DNS-SD service type is, if Phyle reaches it.
    pub fn of_type(ty_domain: &str) -> Option<Self> {
        let ty = ty_domain.trim_end_matches('.').to_ascii_lowercase();
        match ty.as_str() {
            "_smb._tcp.local" => Some(Self::Smb),
            "_sftp-ssh._tcp.local" | "_ssh._tcp.local" => Some(Self::Sftp),
            _ => None,
        }
    }

    fn default_port(self) -> u16 {
        match self {
            Self::Smb => 445,
            Self::Sftp => 22,
        }
    }

    fn scheme(self) -> &'static str {
        match self {
            Self::Smb => "smb",
            Self::Sftp => "sftp",
        }
    }
}

/// One thing mDNS reported.
#[derive(Debug, Clone)]
pub enum Seen {
    /// A service's details, which can come again as its addresses arrive.
    Resolved {
        /// The advert's full name, which identifies it.
        instance: String,
        kind: ServiceKind,
        /// Its readable name.
        name: String,
        /// The host it's on, such as `truenas.local.`.
        host: String,
        port: u16,
        addresses: Vec<IpAddr>,
    },
    /// A service that went away.
    Removed { instance: String },
}

#[derive(Debug, Clone, PartialEq)]
struct Advert {
    kind: ServiceKind,
    name: String,
    host: String,
    port: u16,
    addresses: BTreeSet<IpAddr>,
}

/// A server found on the network.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NetworkServer {
    /// Its host name, which stays the same while it's seen.
    pub id: String,
    /// The name it advertises, such as `truenas`.
    pub name: String,
    /// Its host name, such as `truenas.local`.
    pub host: String,
    /// Its addresses, the most usable first.
    pub addresses: Vec<String>,
    /// What it offers, SMB first.
    pub services: Vec<NetworkService>,
}

/// One way into a server.
#[derive(Debug, Clone, PartialEq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NetworkService {
    pub kind: ServiceKind,
    pub port: u16,
    /// The address to connect to, as Connect to Server takes it, such as
    /// `smb://10.0.0.20`.
    pub address: String,
    /// The saved remote that already is this server, if there is one.
    pub remote: Option<String>,
}

/// Where SFTP remotes' SSH settings send them, by the remotes' ids.
pub type SshHosts = HashMap<String, SshHost>;

/// Where an SFTP remote's SSH settings send it: the host name and port
/// `ssh -G` gives for what it saves, which may be an alias such as `agents`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshHost {
    /// What was asked: the remote's server, port and user, as saved. An
    /// edit changes them, and the answer no longer counts.
    pub asked: Asked,
    pub hostname: String,
    pub port: u16,
}

/// An SFTP remote's server, port and user, as saved.
pub type Asked = (String, Option<u16>, Option<String>);

/// What an SFTP remote asks `ssh -G` about.
pub fn asked_of(target: &SftpTarget) -> Asked {
    (target.host.clone(), target.port, target.user.clone())
}

/// Everything mDNS has seen and not seen go.
#[derive(Debug, Default)]
pub struct Servers {
    adverts: HashMap<String, Advert>,
}

impl Servers {
    /// Takes in what mDNS saw, returning whether anything changed.
    pub fn apply(&mut self, seen: Seen) -> bool {
        match seen {
            // Names in DNS are the same in any case.
            Seen::Removed { instance } => self
                .adverts
                .remove(&instance.to_ascii_lowercase())
                .is_some(),
            Seen::Resolved {
                instance,
                kind,
                name,
                host,
                port,
                addresses,
            } => {
                let instance = instance.to_ascii_lowercase();
                let host = host.trim_end_matches('.').to_ascii_lowercase();
                if host.is_empty() {
                    return false;
                }
                let name: String = name.chars().take(NAME_MAX).collect();
                if let Some(advert) = self.adverts.get_mut(&instance) {
                    // The same advert with more addresses, or moved.
                    let mut next = advert.clone();
                    if next.host != host || next.port != port {
                        next.addresses.clear();
                    }
                    next.kind = kind;
                    next.name = name;
                    next.host = host;
                    next.port = port;
                    next.addresses.extend(addresses);
                    let changed = next != *advert;
                    *advert = next;
                    return changed;
                }
                if self.adverts.len() >= MAX_ADVERTS {
                    return false;
                }
                self.adverts.insert(
                    instance,
                    Advert {
                        kind,
                        name,
                        host,
                        port,
                        addresses: addresses.into_iter().collect(),
                    },
                );
                true
            }
        }
    }

    /// The servers, one per host, by name, each matched against `saved`.
    #[cfg(test)]
    pub fn list(&self, saved: &[RemoteConfig]) -> Vec<NetworkServer> {
        self.list_with(saved, &SshHosts::new())
    }

    /// The servers, one per host, by name, each matched against `saved`,
    /// with SFTP remotes where `ssh` says their SSH settings send them.
    pub fn list_with(&self, saved: &[RemoteConfig], ssh: &SshHosts) -> Vec<NetworkServer> {
        let mut hosts: HashMap<&str, Vec<&Advert>> = HashMap::new();
        for advert in self.adverts.values() {
            hosts.entry(advert.host.as_str()).or_default().push(advert);
        }

        let mut servers: Vec<NetworkServer> = hosts
            .into_iter()
            .map(|(host, mut adverts)| {
                // SMB's name first, then the rest in a fixed order.
                adverts.sort_by(|a, b| (a.kind, &a.name, a.port).cmp(&(b.kind, &b.name, b.port)));
                let addresses = ordered(adverts.iter().flat_map(|advert| &advert.addresses));
                let mut services: Vec<NetworkService> = Vec::new();
                for advert in &adverts {
                    if services
                        .iter()
                        .any(|service| service.kind == advert.kind && service.port == advert.port)
                    {
                        continue;
                    }
                    services.push(NetworkService {
                        kind: advert.kind,
                        port: advert.port,
                        address: address(advert.kind, advert.port, &addresses, host),
                        remote: matching(saved, ssh, advert.kind, advert.port, &addresses, host),
                    });
                }
                NetworkServer {
                    id: host.to_string(),
                    name: adverts[0].name.clone(),
                    host: host.to_string(),
                    addresses: addresses.iter().map(IpAddr::to_string).collect(),
                    services,
                }
            })
            .collect();

        servers.sort_by(|a, b| (a.name.to_lowercase(), &a.id).cmp(&(b.name.to_lowercase(), &b.id)));
        servers.truncate(MAX_SERVERS);
        servers
    }
}

/// `addresses` without repeats, the most usable first: IPv4, then IPv6,
/// then link-local IPv6, which needs an interface to be reached.
fn ordered<'a>(addresses: impl Iterator<Item = &'a IpAddr>) -> Vec<IpAddr> {
    let mut all: Vec<IpAddr> = addresses
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    all.sort_by_key(|address| match address {
        IpAddr::V4(_) => 0,
        IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) == 0xfe80 => 2,
        IpAddr::V6(_) => 1,
    });
    all
}

/// The address of a service on `host` by that name, when this computer finds
/// the name at one of the server's `addresses`: it keeps working when the
/// server's address changes. `found` is what the name resolved to here.
pub fn named_address(
    kind: ServiceKind,
    port: u16,
    host: &str,
    addresses: &[String],
    found: &[IpAddr],
) -> Option<String> {
    let host = host.trim_end_matches('.');
    let known = found
        .iter()
        .any(|ip| addresses.iter().any(|address| address == &ip.to_string()));
    if host.is_empty() || !known {
        return None;
    }
    Some(if port == kind.default_port() {
        format!("{}://{host}", kind.scheme())
    } else {
        format!("{}://{host}:{port}", kind.scheme())
    })
}

/// What Connect to Server is given for a service: its first usable address,
/// or the host's name, with the port when it isn't the protocol's own.
fn address(kind: ServiceKind, port: u16, addresses: &[IpAddr], host: &str) -> String {
    let at = match addresses.first() {
        Some(IpAddr::V6(v6)) if (v6.segments()[0] & 0xffc0) != 0xfe80 => format!("[{v6}]"),
        Some(IpAddr::V4(v4)) => v4.to_string(),
        _ => host.to_string(),
    };
    if port == kind.default_port() {
        format!("{}://{at}", kind.scheme())
    } else {
        format!("{}://{at}:{port}", kind.scheme())
    }
}

/// The saved remote that is this service's server as a whole: an SMB remote
/// with no share, or an SFTP remote, on one of its addresses or its name, at
/// its port. An SFTP remote is where its SSH settings in `ssh` send it, when
/// they've been read for it as it's saved now.
fn matching(
    saved: &[RemoteConfig],
    ssh: &SshHosts,
    kind: ServiceKind,
    port: u16,
    addresses: &[IpAddr],
    host: &str,
) -> Option<String> {
    let names = [
        host.to_string(),
        host.trim_end_matches(".local").to_string(),
    ];
    let is_this = |saved_host: &str| match saved_host.parse::<IpAddr>() {
        Ok(ip) => addresses.contains(&ip),
        Err(_) => {
            let saved_host = saved_host.trim_end_matches('.').to_ascii_lowercase();
            names.contains(&saved_host)
        }
    };

    let mut found: Vec<&RemoteConfig> = saved
        .iter()
        .filter(|config| match kind {
            ServiceKind::Smb => {
                is_smb_scheme(&config.scheme)
                    && SmbTarget::of(config).is_ok_and(|target| {
                        target.share.is_none() && target.port == port && is_this(&target.host)
                    })
            }
            ServiceKind::Sftp => {
                config.scheme.eq_ignore_ascii_case("sftp")
                    && SftpTarget::of(config).is_ok_and(|target| {
                        let learned = ssh
                            .get(&config.id)
                            .filter(|learned| learned.asked == asked_of(&target));
                        let (at, on) = match learned {
                            Some(learned) => (learned.hostname.as_str(), learned.port),
                            None => (target.host.as_str(), target.port.unwrap_or(22)),
                        };
                        on == port && is_this(at)
                    })
            }
        })
        .collect();
    // The same answer every time when more than one matches.
    found.sort_by(|a, b| a.id.cmp(&b.id));
    found.first().map(|config| config.id.clone())
}

#[cfg(test)]
mod tests;
