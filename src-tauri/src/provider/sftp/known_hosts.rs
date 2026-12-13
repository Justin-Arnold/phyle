//! Server keys: looking one up in `known_hosts` files, recording one the
//! user trusts, and holding a key nobody has answered for yet.
//!
//! The reader follows OpenSSH's format: `[host]:port` names, comma lists,
//! `*` and `?` wildcards, `!` negation, hashed `|1|` names and the
//! `@revoked` marker. `@cert-authority` lines are skipped, since Phyle
//! doesn't take host certificates, and so is any line it can't read, so one
//! odd line never hides the rest of the file.

use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use hmac::{Hmac, Mac};
use russh::keys::{Algorithm, HashAlg, PublicKey};
use serde::Serialize;
use sha1::Sha1;

use crate::error::{Error, ErrorKind, Result};
use crate::remote::remote_root_uri;

/// How many unanswered keys are held at once.
const PENDING: usize = 32;

/// What the files say about a server's key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Found {
    Known,
    /// Marked `@revoked`.
    Revoked {
        file: PathBuf,
        line: usize,
    },
    /// A key of the same type is on record, and it isn't this one.
    Changed {
        file: PathBuf,
        line: usize,
    },
    Unknown,
}

/// One line that names the host.
struct Line {
    file: PathBuf,
    number: usize,
    revoked: bool,
    key: PublicKey,
}

/// The lines in `files` that name `name`, in order. Missing files are
/// skipped.
fn lines_for(files: &[PathBuf], name: &str) -> Vec<Line> {
    let mut found = Vec::new();
    for file in files {
        let Ok(text) = fs::read_to_string(file) else {
            continue;
        };
        for (index, raw) in text.lines().enumerate() {
            let mut fields = raw.split_whitespace();
            let Some(mut first) = fields.next() else {
                continue;
            };
            if first.starts_with('#') {
                continue;
            }
            let mut revoked = false;
            if first.starts_with('@') {
                match first {
                    "@revoked" => revoked = true,
                    _ => continue,
                }
                let Some(hosts) = fields.next() else {
                    continue;
                };
                first = hosts;
            }
            let (Some(kind), Some(data)) = (fields.next(), fields.next()) else {
                continue;
            };
            if !names_host(first, name) {
                continue;
            }
            let Ok(key) = PublicKey::from_openssh(&format!("{kind} {data}")) else {
                continue;
            };
            found.push(Line {
                file: file.clone(),
                number: index + 1,
                revoked,
                key,
            });
        }
    }
    found
}

/// What `files` say about `key` for the server recorded as `name`.
pub fn check(files: &[PathBuf], name: &str, key: &PublicKey) -> Found {
    let lines = lines_for(files, name);
    if let Some(line) = lines
        .iter()
        .find(|line| line.revoked && line.key.key_data() == key.key_data())
    {
        return Found::Revoked {
            file: line.file.clone(),
            line: line.number,
        };
    }
    if lines
        .iter()
        .any(|line| !line.revoked && line.key.key_data() == key.key_data())
    {
        return Found::Known;
    }
    match lines
        .iter()
        .find(|line| !line.revoked && line.key.algorithm() == key.algorithm())
    {
        Some(line) => Found::Changed {
            file: line.file.clone(),
            line: line.number,
        },
        None => Found::Unknown,
    }
}

/// The key types on record for `name`, in the order they're found.
pub fn known_algorithms(files: &[PathBuf], name: &str) -> Vec<Algorithm> {
    let mut algorithms: Vec<Algorithm> = Vec::new();
    for line in lines_for(files, name) {
        let algorithm = line.key.algorithm();
        if !line.revoked && !algorithms.contains(&algorithm) {
            algorithms.push(algorithm);
        }
    }
    algorithms
}

/// Whether the comma-separated `patterns` name `name`: one of them matches
/// it and none of its `!` patterns does.
fn names_host(patterns: &str, name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let mut matched = false;
    for pattern in patterns.split(',') {
        if let Some(hashed) = pattern.strip_prefix("|1|") {
            matched |= hashed_matches(hashed, &name);
        } else if let Some(negated) = pattern.strip_prefix('!') {
            if wildcard(&negated.to_ascii_lowercase(), &name) {
                return false;
            }
        } else {
            matched |= wildcard(&pattern.to_ascii_lowercase(), &name);
        }
    }
    matched
}

/// `salt|hash` from a hashed name, checked against `name`.
fn hashed_matches(hashed: &str, name: &str) -> bool {
    let Some((salt, hash)) = hashed.split_once('|') else {
        return false;
    };
    let (Ok(salt), Ok(hash)) = (STANDARD.decode(salt), STANDARD.decode(hash)) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(&salt) else {
        return false;
    };
    mac.update(name.as_bytes());
    mac.verify_slice(&hash).is_ok()
}

/// ssh's pattern match: `*` is any run of characters and `?` any one.
fn wildcard(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// Adds `key` for `name` at the end of `file`, hashing the name when
/// `hashed`. A missing file is made with mode 600, in a folder made with
/// mode 700.
pub fn append(file: &Path, name: &str, key: &PublicKey, hashed: bool) -> std::io::Result<()> {
    if let Some(parent) = file.parent() {
        if !parent.as_os_str().is_empty() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(parent)?;
        }
    }
    let mut handle = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .mode(0o600)
        .open(file)?;

    let mut needs_newline = false;
    let length = handle.seek(SeekFrom::End(0))?;
    if length > 0 {
        handle.seek(SeekFrom::End(-1))?;
        let mut last = [0u8; 1];
        handle.read_exact(&mut last)?;
        needs_newline = last[0] != b'\n';
    }

    let recorded = if hashed {
        hash_name(name)
    } else {
        name.to_string()
    };
    let mut key = key.clone();
    key.set_comment("");
    let key = key
        .to_openssh()
        .map_err(|error| std::io::Error::other(error.to_string()))?;
    let line = format!(
        "{}{recorded} {}\n",
        if needs_newline { "\n" } else { "" },
        key.trim()
    );
    handle.write_all(line.as_bytes())
}

/// `name` hashed as `HashKnownHosts` writes it.
fn hash_name(name: &str) -> String {
    let salt: [u8; 20] = rand::random();
    let mut mac = Hmac::<Sha1>::new_from_slice(&salt).expect("HMAC takes any key length");
    mac.update(name.to_ascii_lowercase().as_bytes());
    format!(
        "|1|{}|{}",
        STANDARD.encode(salt),
        STANDARD.encode(mac.finalize().into_bytes())
    )
}

/// A server key shown to the user to trust.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct HostKey {
    /// The server, as its key is recorded: the host name or its alias.
    pub host: String,
    pub port: u16,
    /// The key type, such as `ssh-ed25519`.
    pub algorithm: String,
    /// `SHA256:…`, as `ssh` shows it.
    pub fingerprint: String,
}

/// A key the server offered that isn't on record, and where trusting it
/// writes it.
#[derive(Debug, Clone)]
pub struct Pending {
    pub remote: String,
    pub shown: HostKey,
    /// The name to record it under.
    pub name: String,
    pub key: PublicKey,
    pub file: PathBuf,
    pub hashed: bool,
}

/// Keys waiting for the user's answer, one per remote.
#[derive(Debug, Default)]
pub struct HostKeys {
    pending: Mutex<VecDeque<Pending>>,
}

impl HostKeys {
    /// Holds `pending` until it's trusted, replacing any earlier one for the
    /// same remote and dropping the oldest past [`PENDING`].
    pub fn hold(&self, pending: Pending) {
        let Ok(mut held) = self.pending.lock() else {
            return;
        };
        held.retain(|held| held.remote != pending.remote);
        held.push_back(pending);
        while held.len() > PENDING {
            held.pop_front();
        }
    }

    /// The key waiting for `remote`, if there is one.
    pub fn pending(&self, remote: &str) -> Option<HostKey> {
        self.pending.lock().ok().and_then(|held| {
            held.iter()
                .find(|held| held.remote == remote)
                .map(|held| held.shown.clone())
        })
    }

    /// Records the key waiting for `remote`, if it's the one with
    /// `fingerprint`, the one the user was shown.
    pub fn trust(&self, remote: &str, fingerprint: &str) -> Result<()> {
        let refuse = |message: &str| {
            Error::new(ErrorKind::RemoteConfig, message).at(remote_root_uri(remote))
        };
        let pending = {
            let mut held = self
                .pending
                .lock()
                .map_err(|_| refuse("Server keys are unavailable."))?;
            let index = held
                .iter()
                .position(|held| held.remote == remote && held.shown.fingerprint == fingerprint)
                .ok_or_else(|| refuse("That server key is no longer waiting to be trusted. Connect again to see the server's key."))?;
            held.remove(index).expect("the position was just found")
        };

        append(&pending.file, &pending.name, &pending.key, pending.hashed).map_err(|error| {
            Error::new(
                ErrorKind::Io,
                format!(
                    "The server's key couldn't be written to {}: {error}",
                    pending.file.display()
                ),
            )
            .at(remote_root_uri(remote))
        })
    }
}

/// `SHA256:…` for `key`.
pub fn fingerprint(key: &PublicKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;
    use crate::backend::scratch::Scratch;

    const ED25519: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIHaYwAqerknPaUuI9896nG0aw7WnBHJ2sd+gKbefmyUZ";
    const OTHER_ED25519: &str =
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFQEJ9Q3yiPLcLovbNA7Wp6eK1bogT1yWEKnirx4kOiN";
    const ECDSA: &str = "ecdsa-sha2-nistp256 AAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBGjdiWHveyG53hVzMaD26S+jz/EEbTDjBkHKwTsfHEvARaJRARDed/gmaYx5388JIDT0ZF3puCspkyoBmSpAJ4I=";

    fn key(text: &str) -> PublicKey {
        PublicKey::from_openssh(text).expect("a test key")
    }

    fn file(root: &Path, text: &str) -> Vec<PathBuf> {
        let path = root.join("known_hosts");
        fs::write(&path, text).unwrap();
        vec![path]
    }

    #[test]
    fn a_host_is_found_by_name_port_list_and_wildcard() {
        let root = Scratch::new("known-names");
        let files = file(
            &root,
            &format!(
                "# a comment\n\nagents,10.0.0.152 {ED25519}\n[box]:2222 {ED25519}\n*.lab {ED25519}\n"
            ),
        );
        let ed25519 = key(ED25519);

        for name in ["10.0.0.152", "AGENTS", "[box]:2222", "nas.lab"] {
            assert_eq!(check(&files, name, &ed25519), Found::Known, "{name}");
        }
        for name in ["box", "[10.0.0.152]:2222", "nas.lab.other"] {
            assert_eq!(check(&files, name, &ed25519), Found::Unknown, "{name}");
        }
    }

    #[test]
    fn a_negated_pattern_wins_over_a_match() {
        let root = Scratch::new("known-negated");
        let files = file(&root, &format!("*.lab,!secret.lab {ED25519}\n"));
        assert_eq!(check(&files, "nas.lab", &key(ED25519)), Found::Known);
        assert_eq!(check(&files, "secret.lab", &key(ED25519)), Found::Unknown);
    }

    #[test]
    fn hashed_names_are_matched_and_written() {
        let root = Scratch::new("known-hashed");
        let path = root.join("known_hosts");
        append(&path, "[box]:2222", &key(ED25519), true).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("|1|"), "{text}");
        assert!(!text.contains("box"));
        assert_eq!(
            check(std::slice::from_ref(&path), "[box]:2222", &key(ED25519)),
            Found::Known
        );
        assert_eq!(check(&[path], "box", &key(ED25519)), Found::Unknown);
    }

    #[test]
    fn a_different_key_of_the_same_type_is_a_change_and_another_type_is_unknown() {
        let root = Scratch::new("known-changed");
        let files = file(&root, &format!("h {ECDSA}\nh {ED25519}\n"));

        assert_eq!(
            check(&files, "h", &key(OTHER_ED25519)),
            Found::Changed {
                file: files[0].clone(),
                line: 2
            }
        );

        let files = file(&root, &format!("h {ECDSA}\n"));
        assert_eq!(check(&files, "h", &key(ED25519)), Found::Unknown);
        assert_eq!(known_algorithms(&files, "h"), [key(ECDSA).algorithm()]);
    }

    #[test]
    fn a_key_on_record_anywhere_is_known_even_beside_another() {
        let root = Scratch::new("known-two");
        let files = file(&root, &format!("h {OTHER_ED25519}\nh {ED25519}\n"));
        assert_eq!(check(&files, "h", &key(ED25519)), Found::Known);
    }

    #[test]
    fn revoked_keys_are_refused_and_odd_lines_skipped() {
        let root = Scratch::new("known-markers");
        let files = file(
            &root,
            &format!(
                "@cert-authority * {OTHER_ED25519}\nh ssh-ed25519 notbase64\nh\n@revoked h {ED25519}\nh {ED25519}\n"
            ),
        );
        assert!(matches!(
            check(&files, "h", &key(ED25519)),
            Found::Revoked { line: 4, .. }
        ));
        assert_eq!(
            check(&files, "h", &key(OTHER_ED25519)),
            Found::Changed {
                file: files[0].clone(),
                line: 5
            }
        );
    }

    #[test]
    fn missing_files_are_skipped() {
        let root = Scratch::new("known-missing");
        let files = vec![
            root.join("none"),
            file(&root, &format!("h {ED25519}\n")).remove(0),
        ];
        assert_eq!(check(&files, "h", &key(ED25519)), Found::Known);
    }

    #[test]
    fn a_trusted_key_is_appended_to_a_new_private_file() {
        let root = Scratch::new("known-append");
        let path = root.join(".ssh/known_hosts");
        append(&path, "h", &key(&format!("{ED25519} comment")), false).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), format!("h {ED25519}\n"));
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(root.join(".ssh"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );

        fs::write(&path, format!("h {ED25519}")).unwrap();
        append(&path, "[h]:2222", &key(ECDSA), false).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            format!("h {ED25519}\n[h]:2222 {ECDSA}\n"),
            "a last line without a newline gets one"
        );
    }

    #[test]
    fn only_the_key_the_user_was_shown_is_trusted() {
        let root = Scratch::new("known-trust");
        let path = root.join("known_hosts");
        let keys = HostKeys::default();
        let pending = |remote: &str, text: &str| Pending {
            remote: remote.to_string(),
            shown: HostKey {
                host: "h".to_string(),
                port: 22,
                algorithm: "ssh-ed25519".to_string(),
                fingerprint: fingerprint(&key(text)),
            },
            name: "h".to_string(),
            key: key(text),
            file: path.clone(),
            hashed: false,
        };

        keys.hold(pending("a", ED25519));
        assert_eq!(
            keys.pending("a").unwrap().fingerprint,
            fingerprint(&key(ED25519))
        );
        assert_eq!(keys.pending("b"), None);

        let wrong = keys.trust("a", &fingerprint(&key(OTHER_ED25519)));
        assert_eq!(wrong.unwrap_err().kind, ErrorKind::RemoteConfig);
        assert!(!path.exists());

        keys.trust("a", &fingerprint(&key(ED25519))).unwrap();
        assert_eq!(
            check(std::slice::from_ref(&path), "h", &key(ED25519)),
            Found::Known
        );
        assert_eq!(keys.pending("a"), None, "a trusted key stops waiting");
    }

    #[test]
    fn a_newer_key_for_a_remote_replaces_the_older_and_the_oldest_go_first() {
        let keys = HostKeys::default();
        let pending = |remote: String, text: &str| Pending {
            remote,
            shown: HostKey {
                host: "h".to_string(),
                port: 22,
                algorithm: String::new(),
                fingerprint: fingerprint(&key(text)),
            },
            name: "h".to_string(),
            key: key(text),
            file: PathBuf::from("/nonexistent"),
            hashed: false,
        };

        keys.hold(pending("a".to_string(), ED25519));
        keys.hold(pending("a".to_string(), OTHER_ED25519));
        assert_eq!(
            keys.pending("a").unwrap().fingerprint,
            fingerprint(&key(OTHER_ED25519))
        );

        for number in 0..PENDING {
            keys.hold(pending(format!("r{number}"), ED25519));
        }
        assert_eq!(keys.pending("a"), None);
        assert!(keys.pending("r0").is_some());
    }

    #[test]
    fn wildcards_match_as_ssh_does() {
        assert!(wildcard("*", "anything"));
        assert!(wildcard("10.0.0.*", "10.0.0.152"));
        assert!(wildcard("h?st", "host"));
        assert!(wildcard("*.lab*", "nas.lab118.xyz"));
        assert!(!wildcard("h?st", "hst"));
        assert!(!wildcard("*.lab", "lab"));
    }
}
