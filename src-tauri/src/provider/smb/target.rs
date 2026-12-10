//! Where an SMB remote connects and who it logs in as, from the saved
//! remote's fields. An address with a share (`smb://nas/Media`) is that
//! share; one without (`smb://nas`) is the whole server, whose shares are the
//! folders at its top.

use std::collections::HashMap;

use url::{Host, Url};

use crate::error::{Error, ErrorKind, Result};
use crate::remote::{remote_root_uri, RemoteConfig};

/// SMB's port.
pub const PORT: u16 = 445;

/// Whether `scheme` names SMB.
pub fn is_smb_scheme(scheme: &str) -> bool {
    scheme.eq_ignore_ascii_case("smb") || scheme.eq_ignore_ascii_case("cifs")
}

/// Who a remote logs in as.
#[derive(Clone, PartialEq, Eq)]
pub enum Login {
    /// A user, with a password that's `None` when the saved one isn't
    /// available, such as with the keyring locked.
    User {
        user: String,
        password: Option<String>,
        domain: Option<String>,
    },
    /// No user: an anonymous session.
    Anonymous,
}

impl std::fmt::Debug for Login {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Login::User {
                user,
                password,
                domain,
            } => formatter
                .debug_struct("User")
                .field("user", user)
                .field("password", &password.as_ref().map(|_| "…"))
                .field("domain", domain)
                .finish(),
            Login::Anonymous => formatter.write_str("Anonymous"),
        }
    }
}

/// A saved SMB remote, as far as connecting goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub remote: String,
    /// The server's name or address, without brackets.
    pub host: String,
    pub port: u16,
    /// The share, or `None` for the whole server.
    pub share: Option<String>,
    /// The folder inside the share the remote is rooted at, without slashes
    /// at either end; empty for the share's top.
    pub root: String,
    pub login: Login,
}

impl Target {
    pub fn of(config: &RemoteConfig) -> Result<Self> {
        let refuse = |message: &str| {
            Error::new(ErrorKind::RemoteConfig, message.to_string()).at(remote_root_uri(&config.id))
        };
        if !is_smb_scheme(&config.scheme) {
            return Err(refuse("This remote isn't an SMB remote."));
        }
        let option = |name: &str| option(&config.options, name);

        let endpoint = option("endpoint")
            .or_else(|| option("url"))
            .or_else(|| option("share"))
            .ok_or_else(|| refuse("The SMB server isn't set."))?;
        let url = parse_endpoint(&endpoint).map_err(|message| refuse(&message))?;
        let host = match url.host() {
            Some(Host::Domain(name)) if !name.is_empty() => name.to_string(),
            Some(Host::Ipv4(address)) => address.to_string(),
            Some(Host::Ipv6(address)) => address.to_string(),
            _ => return Err(refuse("The SMB address has no server in it.")),
        };
        let port = match option("port") {
            Some(port) => port
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| refuse(&format!("{port} isn't a port number.")))?,
            None => url.port().unwrap_or(PORT),
        };

        let mut segments: Vec<String> = url
            .path_segments()
            .map(|segments| {
                segments
                    .filter(|segment| !segment.is_empty())
                    .map(decode)
                    .collect()
            })
            .unwrap_or_default();
        let share = (!segments.is_empty()).then(|| segments.remove(0));
        let root =
            clean_folder(&[segments.join("/"), config.root.clone().unwrap_or_default()].join("/"))
                .map_err(|message| refuse(&message))?;
        if share.is_none() && !root.is_empty() {
            return Err(refuse("Choose a share for the folder."));
        }

        let mut user = option("username")
            .or_else(|| option("user"))
            .or_else(|| Some(decode(url.username())).filter(|user| !user.trim().is_empty()));
        let mut domain = option("domain").or_else(|| option("workgroup"));
        // `DOMAIN\user` and `DOMAIN;user`, as Windows and GVFS write them.
        if let Some(written) = user.clone() {
            if let Some((before, after)) = written.split_once(['\\', ';']) {
                if !before.is_empty() && !after.is_empty() {
                    domain.get_or_insert_with(|| before.to_string());
                    user = Some(after.to_string());
                }
            }
        }
        // A password option that's present but empty is one the keyring
        // couldn't give back; it never turns into an anonymous login.
        let password = match config.options.get("password") {
            Some(password) => Some(Some(password.clone()).filter(|password| !password.is_empty())),
            None => url.password().map(|password| Some(decode(password))),
        };
        let login = match (user, password) {
            (Some(user), password) => Login::User {
                user,
                password: password.unwrap_or(Some(String::new())),
                domain,
            },
            (None, Some(None)) => Login::User {
                user: String::new(),
                password: None,
                domain,
            },
            (None, Some(Some(password))) if !password.is_empty() => {
                return Err(refuse("A password needs a user name to go with it."))
            }
            (None, _) => Login::Anonymous,
        };

        Ok(Self {
            remote: config.id.clone(),
            host,
            port,
            share,
            root,
            login,
        })
    }

    /// `host:port` to connect to, with an IPv6 address in brackets.
    pub fn address(&self) -> String {
        if self.host.contains(':') {
            format!("[{}]:{}", self.host, self.port)
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

fn option(options: &HashMap<String, String>, name: &str) -> Option<String> {
    options
        .get(name)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Reads `smb://server/share/folder`, `cifs://…`, `//server/share`,
/// `\\server\share` and a bare `server/share`. The share and folder are
/// optional.
fn parse_endpoint(endpoint: &str) -> std::result::Result<Url, String> {
    let endpoint = endpoint.trim();
    let written = if let Some(rest) = endpoint.strip_prefix("\\\\") {
        format!("smb://{}", rest.replace('\\', "/"))
    } else if endpoint.starts_with("//") {
        format!("smb:{endpoint}")
    } else if endpoint.contains("://") {
        endpoint.to_string()
    } else {
        format!("smb://{endpoint}")
    };
    let url = Url::parse(&written.replace(' ', "%20"))
        .map_err(|error| format!("{endpoint} isn't an SMB address: {error}."))?;
    if !is_smb_scheme(url.scheme()) {
        return Err(format!(
            "{endpoint} isn't an SMB address. Write it as smb://server or smb://server/share."
        ));
    }
    Ok(url)
}

/// A folder inside a share, without slashes at the ends or empty parts.
fn clean_folder(folder: &str) -> std::result::Result<String, String> {
    let mut parts = Vec::new();
    for part in folder.split(['/', '\\']) {
        match part.trim() {
            "" | "." => {}
            ".." => return Err("The folder can't go above the share.".to_string()),
            _ => parts.push(part),
        }
    }
    Ok(parts.join("/"))
}

fn decode(text: &str) -> String {
    percent_encoding::percent_decode_str(text)
        .decode_utf8_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(options: &[(&str, &str)], root: Option<&str>) -> RemoteConfig {
        RemoteConfig {
            id: "nas".to_string(),
            name: "NAS".to_string(),
            scheme: "smb".to_string(),
            root: root.map(str::to_string),
            options: options
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
        }
    }

    fn target(options: &[(&str, &str)]) -> Target {
        Target::of(&config(options, None)).expect("a valid remote")
    }

    #[test]
    fn a_share_address_names_the_server_share_and_folder() {
        let media = Target::of(&config(
            &[
                ("endpoint", "smb://nas.local/Media/TV Shows"),
                ("username", "me"),
                ("password", "secret"),
            ],
            Some("/Season 1/"),
        ))
        .unwrap();
        assert_eq!(media.host, "nas.local");
        assert_eq!(media.port, 445);
        assert_eq!(media.share.as_deref(), Some("Media"));
        assert_eq!(media.root, "TV Shows/Season 1");
        assert_eq!(media.address(), "nas.local:445");
        assert_eq!(
            media.login,
            Login::User {
                user: "me".to_string(),
                password: Some("secret".to_string()),
                domain: None,
            }
        );
    }

    #[test]
    fn a_server_alone_is_the_whole_server() {
        let server = target(&[("endpoint", "smb://10.0.0.20"), ("username", "me")]);
        assert_eq!(server.share, None);
        assert_eq!(server.root, "");
        assert_eq!(server.address(), "10.0.0.20:445");

        let slash = target(&[("endpoint", "smb://10.0.0.20/")]);
        assert_eq!(slash.share, None);

        let folder =
            Target::of(&config(&[("endpoint", "smb://10.0.0.20")], Some("docs"))).unwrap_err();
        assert_eq!(folder.kind, ErrorKind::RemoteConfig);
        assert_eq!(folder.message, "Choose a share for the folder.");
    }

    #[test]
    fn every_way_of_writing_an_address_is_read() {
        for written in [
            "smb://nas/Media",
            "cifs://nas/Media",
            "//nas/Media",
            "\\\\nas\\Media",
            "nas/Media",
        ] {
            let read = target(&[("endpoint", written)]);
            assert_eq!(
                (read.host.as_str(), read.share.as_deref()),
                ("nas", Some("Media")),
                "{written}"
            );
        }

        let ported = target(&[("endpoint", "smb://nas:4455/Media")]);
        assert_eq!(ported.address(), "nas:4455");
        let option = target(&[("endpoint", "smb://nas/Media"), ("port", "1445")]);
        assert_eq!(option.port, 1445);

        let ipv6 = target(&[("endpoint", "smb://[fd00::20]:4455/Media")]);
        assert_eq!(ipv6.host, "fd00::20");
        assert_eq!(ipv6.address(), "[fd00::20]:4455");

        let encoded = target(&[("endpoint", "smb://nas/My%20Files/a%2Fb")]);
        assert_eq!(encoded.share.as_deref(), Some("My Files"));
        assert_eq!(encoded.root, "a/b");

        for bad in ["http://nas/Media", "smb://"] {
            let error = Target::of(&config(&[("endpoint", bad)], None)).unwrap_err();
            assert_eq!(error.kind, ErrorKind::RemoteConfig, "{bad}");
            assert_eq!(error.path.as_deref(), Some("remote://nas/"));
        }
        let escape =
            Target::of(&config(&[("endpoint", "smb://nas/Media")], Some("../x"))).unwrap_err();
        assert_eq!(escape.kind, ErrorKind::RemoteConfig);
    }

    #[test]
    fn the_login_comes_from_the_fields_then_the_address() {
        let from_url = target(&[("endpoint", "smb://me:p%40ss@nas/Media")]);
        assert_eq!(
            from_url.login,
            Login::User {
                user: "me".to_string(),
                password: Some("p@ss".to_string()),
                domain: None,
            }
        );

        let fields = target(&[
            ("endpoint", "smb://other@nas/Media"),
            ("user", "me"),
            ("workgroup", "HOME"),
        ]);
        assert_eq!(
            fields.login,
            Login::User {
                user: "me".to_string(),
                password: Some(String::new()),
                domain: Some("HOME".to_string()),
            }
        );

        for written in ["OFFICE\\me", "OFFICE;me"] {
            let split = target(&[("endpoint", "smb://nas/Media"), ("username", written)]);
            assert_eq!(
                split.login,
                Login::User {
                    user: "me".to_string(),
                    password: Some(String::new()),
                    domain: Some("OFFICE".to_string()),
                },
                "{written}"
            );
        }

        assert_eq!(
            target(&[("endpoint", "smb://nas/Media")]).login,
            Login::Anonymous
        );
    }

    #[test]
    fn a_password_the_keyring_couldnt_give_back_never_becomes_an_anonymous_login() {
        let locked = target(&[
            ("endpoint", "smb://nas/Media"),
            ("username", "me"),
            ("password", ""),
        ]);
        assert_eq!(
            locked.login,
            Login::User {
                user: "me".to_string(),
                password: None,
                domain: None,
            }
        );

        let no_user = target(&[("endpoint", "smb://nas/Media"), ("password", "")]);
        assert!(matches!(no_user.login, Login::User { password: None, .. }));
    }

    #[test]
    fn the_password_never_shows_in_debug_output() {
        let shown = format!(
            "{:?}",
            target(&[
                ("endpoint", "smb://nas/Media"),
                ("username", "me"),
                ("password", "hunter2"),
            ])
        );
        assert!(!shown.contains("hunter2"), "{shown}");
    }
}
