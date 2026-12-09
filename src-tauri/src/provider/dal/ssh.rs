//! A remote's own SFTP session, for what OpenDAL doesn't offer over SFTP:
//! permissions, owners and times, and changing permissions. Only remotes
//! that sign in with a key file or the agent have one; password SFTP goes
//! through its GVFS mount instead.
//!
//! One session is opened on first use and kept with the remote's connection.
//! A failed call drops it and tries once more on a new one, so a session the
//! server closed doesn't hide permissions until the remote is closed.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use openssh::{KnownHosts, SessionBuilder};
use openssh_sftp_client::metadata::{MetaData, Permissions};
use openssh_sftp_client::{Sftp, SftpOptions};
use tokio::sync::Mutex;

use crate::backend::local::perms_from_mode;
use crate::model::Perms;
use crate::remote::sftp_mount::is_password_sftp_config;
use crate::remote::RemoteConfig;

/// What a stat over SFTP adds to OpenDAL's.
#[derive(Debug, Clone, Default)]
pub struct Extra {
    pub created_at: Option<u64>,
    pub accessed_at: Option<u64>,
    pub is_readonly: Option<bool>,
    pub permissions: Option<Perms>,
}

pub struct Ssh {
    endpoint: Option<String>,
    user: Option<String>,
    key: Option<String>,
    known_hosts: Option<String>,
    root: Option<String>,
    session: Mutex<Option<Arc<Sftp>>>,
}

impl Ssh {
    /// The session side for `config`, when it signs in without a password.
    pub fn for_config(config: &RemoteConfig) -> Option<Self> {
        if !config.scheme.eq_ignore_ascii_case("sftp") || is_password_sftp_config(config) {
            return None;
        }

        let option = |name: &str| {
            config
                .options
                .get(name)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
        };

        Some(Self {
            endpoint: option("endpoint"),
            user: option("user").or_else(|| option("username")),
            key: option("key"),
            known_hosts: config
                .options
                .get("known_hosts_strategy")
                .map(|value| value.trim().to_ascii_lowercase()),
            root: config.root.clone(),
            session: Mutex::new(None),
        })
    }

    /// Permissions, owner and times of the object `inner`.
    pub async fn extra(&self, inner: &str) -> Result<Extra, String> {
        let path = self.path(inner)?;
        let metadata = self
            .with_session(|sftp| {
                let path = path.clone();
                async move { sftp.fs().metadata(path).await.map_err(|e| e.to_string()) }
            })
            .await?;
        Ok(extra_from(metadata))
    }

    /// Sets the permission bits of the object `inner` to `mode`.
    pub async fn set_mode(&self, inner: &str, mode: u32) -> Result<(), String> {
        let path = self.path(inner)?;
        let permissions = Permissions::from((mode & 0o7777) as u16);
        self.with_session(|sftp| {
            let path = path.clone();
            async move {
                sftp.fs()
                    .set_permissions(path, permissions)
                    .await
                    .map_err(|e| e.to_string())
            }
        })
        .await
    }

    /// Runs `call` on the kept session, opening one if there is none, and on
    /// a failure once more on a fresh session.
    async fn with_session<T, F, Fut>(&self, call: F) -> Result<T, String>
    where
        F: Fn(Arc<Sftp>) -> Fut,
        Fut: std::future::Future<Output = Result<T, String>>,
    {
        let kept = self.session.lock().await.clone();
        if let Some(sftp) = kept {
            match call(sftp.clone()).await {
                Ok(value) => return Ok(value),
                Err(_) => {
                    let mut session = self.session.lock().await;
                    if session
                        .as_ref()
                        .is_some_and(|held| Arc::ptr_eq(held, &sftp))
                    {
                        *session = None;
                    }
                }
            }
        }

        let sftp = Arc::new(self.connect().await?);
        let result = call(sftp.clone()).await;
        if result.is_ok() {
            *self.session.lock().await = Some(sftp);
        }
        result
    }

    async fn connect(&self) -> Result<Sftp, String> {
        let endpoint = self
            .endpoint
            .as_deref()
            .ok_or_else(|| "SFTP endpoint is not configured.".to_string())?;
        let mut session = SessionBuilder::default();

        if let Some(user) = &self.user {
            session.user(user.clone());
        }
        if let Some(key) = &self.key {
            session.keyfile(key);
        }
        session.known_hosts_check(self.known_hosts()?);

        let session = session
            .connect(endpoint)
            .await
            .map_err(|error| error.to_string())?;
        Sftp::from_session(session, SftpOptions::default())
            .await
            .map_err(|error| error.to_string())
    }

    fn known_hosts(&self) -> Result<KnownHosts, String> {
        match self.known_hosts.as_deref() {
            None | Some("") | Some("strict") => Ok(KnownHosts::Strict),
            Some("accept") => Ok(KnownHosts::Accept),
            Some("add") => Ok(KnownHosts::Add),
            Some(value) => Err(format!("Unknown SFTP known hosts strategy: {value}")),
        }
    }

    /// Where `inner` is on the server: under the remote's root, or the login
    /// folder without one.
    fn path(&self, inner: &str) -> Result<PathBuf, String> {
        let root = self.root.as_deref().unwrap_or("").trim();
        let mut path = if root.is_empty() {
            PathBuf::from(".")
        } else {
            PathBuf::from(root)
        };

        for component in Path::new(inner).components() {
            match component {
                Component::Normal(segment) => path.push(segment),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err("Remote path escapes its root.".to_string());
                }
            }
        }

        Ok(path)
    }
}

fn extra_from(metadata: MetaData) -> Extra {
    let permissions = metadata.permissions();

    Extra {
        created_at: None,
        accessed_at: metadata
            .accessed()
            .and_then(|time| super::seconds(time.as_system_time())),
        is_readonly: permissions.map(|permissions| permissions.readonly()),
        permissions: permissions.map(|permissions| {
            perms_from_mode(mode_of(permissions), metadata.uid(), metadata.gid(), false)
        }),
    }
}

/// The permission bits SFTP reports, as a Unix mode.
fn mode_of(permissions: Permissions) -> u32 {
    [
        (permissions.suid(), 0o4000),
        (permissions.sgid(), 0o2000),
        (permissions.svtx(), 0o1000),
        (permissions.read_by_owner(), 0o400),
        (permissions.write_by_owner(), 0o200),
        (permissions.execute_by_owner(), 0o100),
        (permissions.read_by_group(), 0o040),
        (permissions.write_by_group(), 0o020),
        (permissions.execute_by_group(), 0o010),
        (permissions.read_by_other(), 0o004),
        (permissions.write_by_other(), 0o002),
        (permissions.execute_by_other(), 0o001),
    ]
    .into_iter()
    .filter(|(set, _)| *set)
    .fold(0, |mode, (_, bit)| mode | bit)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn config(options: &[(&str, &str)], root: Option<&str>) -> RemoteConfig {
        RemoteConfig {
            id: "s".to_string(),
            name: "S".to_string(),
            scheme: "sftp".to_string(),
            root: root.map(str::to_string),
            options: options
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect::<HashMap<_, _>>(),
        }
    }

    #[test]
    fn only_sftp_without_a_password_has_a_session_side() {
        assert!(Ssh::for_config(&config(&[("endpoint", "h"), ("key", "/k")], None)).is_some());
        assert!(Ssh::for_config(&config(&[("endpoint", "h"), ("password", "p")], None)).is_none());

        let mut s3 = config(&[("bucket", "b")], None);
        s3.scheme = "s3".to_string();
        assert!(Ssh::for_config(&s3).is_none());
    }

    #[test]
    fn server_paths_stay_under_the_root() {
        let ssh = Ssh::for_config(&config(&[("endpoint", "h")], Some("/srv/files"))).unwrap();
        assert_eq!(ssh.path("a/./b").unwrap(), PathBuf::from("/srv/files/a/b"));
        assert!(ssh.path("a/../../etc").is_err());

        let ssh = Ssh::for_config(&config(&[("endpoint", "h")], None)).unwrap();
        assert_eq!(ssh.path("a").unwrap(), PathBuf::from("./a"));
    }

    #[test]
    fn modes_come_from_every_permission_bit() {
        assert_eq!(mode_of(Permissions::from(0o4755)), 0o4755);
        assert_eq!(mode_of(Permissions::from(0o640)), 0o640);
    }

    #[test]
    fn an_unknown_host_key_rule_is_refused() {
        let ssh = Ssh::for_config(&config(
            &[("endpoint", "h"), ("known_hosts_strategy", "Sometimes")],
            None,
        ))
        .unwrap();
        assert_eq!(
            ssh.known_hosts().unwrap_err(),
            "Unknown SFTP known hosts strategy: sometimes"
        );
    }
}
