//! The keys a remote can sign in with: the agent's, and the key files in
//! `~/.ssh`. Listing them never signs anything, so 1Password doesn't ask.

use std::path::{Path, PathBuf};

use russh::keys::agent::client::AgentClient;
use russh::keys::{PrivateKey, PublicKey};
use serde::Serialize;

use super::known_hosts::fingerprint;
use super::target::{self, Agent, Auth, Target};
use crate::error::Result;

/// One key the SSH agent holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct AgentKey {
    pub fingerprint: String,
    pub algorithm: String,
    pub comment: String,
}

/// One key file in `~/.ssh`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct KeyFile {
    pub path: String,
    pub fingerprint: Option<String>,
    pub algorithm: Option<String>,
    pub comment: String,
    /// It needs a passphrase.
    pub encrypted: bool,
    /// A public key alone, which signs through the agent.
    pub public_only: bool,
}

/// The keys a server could be signed in to with.
#[derive(Debug, Clone, Default, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct Identities {
    pub agent: Vec<AgentKey>,
    /// Why the agent's keys couldn't be listed, when they couldn't.
    pub agent_error: Option<String>,
    pub files: Vec<KeyFile>,
}

/// The keys for `server`: its `IdentityAgent`'s keys and the key files in
/// `ssh_folder`.
pub async fn list(server: &str, ssh_folder: &Path) -> Result<Identities> {
    let agent = match target::parse_endpoint(server) {
        Ok(address) if !address.host.is_empty() => {
            let target = Target {
                remote: String::new(),
                name: address.host.clone(),
                host: address.host,
                port: address.port,
                user: address.user,
                auth: Auth::Ssh,
                root: None,
            };
            target::settings(&target).await?.agent
        }
        _ => Agent::Env,
    };

    let (agent, agent_error) = match agent_keys(&agent).await {
        Ok(keys) => (keys, None),
        Err(error) => (Vec::new(), error),
    };
    Ok(Identities {
        agent,
        agent_error,
        files: key_files(ssh_folder),
    })
}

/// The agent's keys. `Err(None)` when no agent is set up, which isn't worth
/// reporting.
async fn agent_keys(agent: &Agent) -> std::result::Result<Vec<AgentKey>, Option<String>> {
    let socket = agent.socket().ok_or(None)?;
    let mut client = AgentClient::connect_uds(&socket).await.map_err(|error| {
        Some(format!(
            "The SSH agent at {} couldn't be reached: {error}",
            socket.display()
        ))
    })?;
    let identities = client
        .request_identities()
        .await
        .map_err(|error| Some(format!("The SSH agent didn't list its keys: {error}")))?;
    Ok(identities
        .iter()
        .map(|identity| {
            let key = identity.public_key();
            AgentKey {
                fingerprint: fingerprint(&key),
                algorithm: key.algorithm().as_str().to_string(),
                comment: identity.comment().to_string(),
            }
        })
        .collect())
}

/// The private key files in `folder`, and public key files with no private
/// key beside them, by name.
pub fn key_files(folder: &Path) -> Vec<KeyFile> {
    let Ok(read) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = read
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.is_file())
        .collect();
    paths.sort();

    let mut files = Vec::new();
    for path in &paths {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("");
        if name.starts_with("known_hosts") || name == "config" || name == "authorized_keys" {
            continue;
        }
        if let Some(private) = name.strip_suffix(".pub") {
            if path.with_file_name(private).is_file() {
                continue;
            }
            if let Some(public) = read_public(path) {
                files.push(KeyFile {
                    path: path.display().to_string(),
                    fingerprint: Some(fingerprint(&public)),
                    algorithm: Some(public.algorithm().as_str().to_string()),
                    comment: public.comment().to_string(),
                    encrypted: false,
                    public_only: true,
                });
            }
            continue;
        }
        if let Some(file) = read_private(path) {
            files.push(file);
        }
    }
    files
}

fn read_public(path: &Path) -> Option<PublicKey> {
    let text = std::fs::read_to_string(path).ok()?;
    PublicKey::from_openssh(text.trim()).ok()
}

fn read_private(path: &Path) -> Option<KeyFile> {
    // Key files are small; anything big isn't one.
    if std::fs::metadata(path).ok()?.len() > 64 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    if !text.trim_start().starts_with("-----BEGIN ") || !text.contains("PRIVATE KEY-----") {
        return None;
    }

    let mut public_path = path.as_os_str().to_owned();
    public_path.push(".pub");
    let public = read_public(Path::new(&public_path));

    match PrivateKey::from_openssh(&text) {
        Ok(key) => {
            let shown = public.unwrap_or_else(|| key.public_key().clone());
            let comment = match shown.comment().to_string() {
                comment if comment.is_empty() => key.comment().to_string(),
                comment => comment,
            };
            Some(KeyFile {
                path: path.display().to_string(),
                fingerprint: Some(fingerprint(&shown)),
                algorithm: Some(shown.algorithm().as_str().to_string()),
                comment,
                encrypted: key.is_encrypted(),
                public_only: false,
            })
        }
        // An older PEM key: whether it's encrypted shows in its headers.
        Err(_) => Some(KeyFile {
            path: path.display().to_string(),
            fingerprint: public.as_ref().map(fingerprint),
            algorithm: public
                .as_ref()
                .map(|public| public.algorithm().as_str().to_string()),
            comment: public
                .as_ref()
                .map(|public| public.comment().to_string())
                .unwrap_or_default(),
            encrypted: text.contains("ENCRYPTED"),
            public_only: false,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scratch::Scratch;
    use crate::provider::sftp::tests::keys;

    const PUBLIC: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHaYwAqerknPaUuI9896nG0aw7WnBHJ2sd+gKbefmyUZ me@desk";

    #[test]
    fn key_files_lists_private_keys_and_lone_public_ones() {
        let folder = Scratch::new("sftp-identities");
        let mut key = keys::user(1);
        key.set_comment("plain@test");
        std::fs::write(folder.join("id_plain"), keys::openssh(&key)).unwrap();
        std::fs::write(
            folder.join("id_locked"),
            keys::openssh(&keys::encrypted(&key, "secret")),
        )
        .unwrap();
        std::fs::write(folder.join("onepassword.pub"), PUBLIC).unwrap();
        std::fs::write(folder.join("known_hosts"), PUBLIC).unwrap();
        std::fs::write(folder.join("config"), "Host *\n").unwrap();
        std::fs::write(folder.join("notes.txt"), "hello").unwrap();

        let files = key_files(&folder);
        let names: Vec<_> = files
            .iter()
            .map(|file| {
                Path::new(&file.path)
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(names, ["id_locked", "id_plain", "onepassword.pub"]);

        let fingerprint = fingerprint(key.public_key());
        assert!(files[0].encrypted);
        assert_eq!(files[0].fingerprint.as_deref(), Some(fingerprint.as_str()));
        assert!(!files[1].encrypted);
        assert_eq!(files[1].comment, "plain@test");
        assert!(files[2].public_only);
        assert_eq!(files[2].comment, "me@desk");
        assert_eq!(files[2].algorithm.as_deref(), Some("ssh-ed25519"));
    }

    #[test]
    fn a_missing_folder_has_no_keys() {
        assert!(key_files(Path::new("/nonexistent/phyle-ssh")).is_empty());
    }
}
