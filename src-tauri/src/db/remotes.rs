//! Saved remotes. Their settings are JSON in `meta`, but each secret option
//! goes to the keyring, the JSON keeping a reference to it, and a reference
//! no longer used waits in `secret_cleanup` until the keyring lets it go.

use std::collections::{HashMap, HashSet};

use rusqlite::params;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::query::{get_json, put_json, query_all, with_tx, Context, Slot};
use super::{location, now_millis, secrets, Db};
use crate::error::Result;
use crate::remote::RemoteConfig;

pub(super) const REMOTES: Slot = Slot {
    key: "remotes:configs",
    noun: "remote volumes",
};

/// A remote as saved: its settings without secrets, and the keyring
/// reference for each secret option.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedRemote {
    id: String,
    name: String,
    scheme: String,
    #[serde(default)]
    root: Option<String>,
    #[serde(default)]
    options: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    secret_refs: HashMap<String, String>,
}

impl Db {
    /// Every saved remote, with its secrets read back from the keyring.
    ///
    /// Secrets found saved in plain text are moved to the keyring first. If
    /// the keyring or the database refuses, this session uses them as saved
    /// and the move is tried again next time. A secret the keyring cannot
    /// give back is left out, and the remote shows its usual connection
    /// error when used.
    pub fn remote_configs(&self) -> Result<Vec<RemoteConfig>> {
        let mut remotes = self.saved_remotes()?;
        let saved = remotes.clone();

        // A keyring failure leaves `remotes` untouched.
        if self.seal_plain_secrets(&mut remotes).unwrap_or(false) {
            if self.write_remotes(&remotes, &HashSet::new()).is_ok() {
                self.vacuum();
            } else {
                remotes = saved;
            }
        }

        Ok(remotes
            .into_iter()
            .map(|remote| self.unsealed(remote))
            .collect())
    }

    /// Saves a new or changed remote, its secrets going to the keyring.
    ///
    /// A secret option missing from `config` keeps the reference saved
    /// before, so a remote edited while the keyring was locked keeps its
    /// secrets; an empty one clears it. If saving fails, the secrets just
    /// written are removed again.
    pub fn save_remote(&self, config: RemoteConfig) -> Result<()> {
        let mut remotes = self.saved_remotes()?;
        let sealed_plain = self.seal_plain_secrets(&mut remotes)?;

        let held = remotes
            .iter()
            .find(|remote| remote.id == config.id)
            .map(|remote| remote.secret_refs.clone())
            .unwrap_or_default();
        let (sealed, written) = self.sealed(config, &held)?;
        let kept = sealed.secret_refs.values().collect::<HashSet<_>>();
        let stale = held
            .values()
            .filter(|reference| !kept.contains(reference))
            .cloned()
            .collect::<HashSet<_>>();

        match remotes.iter_mut().find(|remote| remote.id == sealed.id) {
            Some(slot) => *slot = sealed,
            None => remotes.push(sealed),
        }
        remotes.sort_by_key(|remote| remote.name.to_lowercase());

        if let Err(error) = self.write_remotes(&remotes, &stale) {
            for reference in written {
                let _ = self.keyring.remove(&reference);
            }
            return Err(error);
        }

        if sealed_plain {
            self.vacuum();
        }
        self.sweep_secrets();
        Ok(())
    }

    /// Forgets a saved remote and queues its secrets for removal. False if
    /// no saved remote has the id.
    pub fn delete_remote(&self, id: &str) -> Result<bool> {
        let mut remotes = self.saved_remotes()?;
        let mut dropped = remotes
            .iter()
            .find(|remote| remote.id == id)
            .map(|remote| remote.secret_refs.values().cloned().collect::<HashSet<_>>())
            .unwrap_or_default();

        let before = remotes.len();
        remotes.retain(|remote| remote.id != id);
        if remotes.len() == before {
            return Ok(false);
        }

        let in_use = remotes
            .iter()
            .flat_map(|remote| remote.secret_refs.values())
            .collect::<HashSet<_>>();
        dropped.retain(|reference| !in_use.contains(reference));

        self.write_remotes(&remotes, &dropped)?;
        self.sweep_secrets();
        Ok(true)
    }

    fn saved_remotes(&self) -> Result<Vec<SavedRemote>> {
        Ok(self
            .run(|conn| get_json(conn, &REMOTES))?
            .unwrap_or_default())
    }

    /// Saves the remotes and, in the same transaction, queues `stale`
    /// references for removal from the keyring.
    fn write_remotes(&self, remotes: &[SavedRemote], stale: &HashSet<String>) -> Result<()> {
        self.run(|conn| {
            with_tx(conn, "Unable to save remote volumes", |tx| {
                put_json(tx, &REMOTES, remotes)?;

                for reference in stale {
                    tx.execute(
                        "INSERT OR IGNORE INTO secret_cleanup (secret_ref, queued_at)
                         VALUES (?1, ?2)",
                        params![reference, now_millis()],
                    )
                    .ctx("Unable to schedule remote credential cleanup")?;
                }

                Ok(())
            })
        })
    }

    /// Removes each queued reference from the keyring, and from the queue
    /// once it is gone. Nothing here fails: what is left waits for the next
    /// save, delete or open.
    pub(super) fn sweep_secrets(&self) {
        let queued: Vec<String> = self
            .run(|conn| {
                query_all(
                    conn,
                    "SELECT secret_ref FROM secret_cleanup ORDER BY queued_at, secret_ref",
                    [],
                    |row| row.get(0),
                )
                .ctx("Unable to read pending remote credential cleanup")
            })
            .unwrap_or_default();

        for reference in queued {
            if self.keyring.remove(&reference).is_err() {
                continue;
            }

            if let Ok(conn) = self.conn.lock() {
                let _ = conn.execute(
                    "DELETE FROM secret_cleanup WHERE secret_ref = ?1",
                    [&reference],
                );
            }
        }
    }

    /// Rewrites the file without the free pages that may still hold secrets
    /// once kept in plain text, and empties the write-ahead log, whose
    /// earlier copies of those pages may hold them too.
    fn vacuum(&self) {
        if let Ok(conn) = self.conn.lock() {
            let _ = conn.execute_batch("VACUUM;");
            let _ = super::checkpoint_truncate(&conn);
        }
        let _ = location::lock_down(&self.path);
    }

    /// Moves secrets saved in plain text to the keyring. Every secret is
    /// written before any remote changes, so a keyring failure leaves the
    /// remotes as they were. True if anything moved.
    fn seal_plain_secrets(&self, remotes: &mut [SavedRemote]) -> Result<bool> {
        let mut taken = remotes
            .iter()
            .flat_map(|remote| remote.secret_refs.values().cloned())
            .collect::<HashSet<_>>();
        // (remote index, option key, reference and secret; none for a blank secret)
        let mut moves = Vec::new();

        for (index, remote) in remotes.iter().enumerate() {
            for (key, value) in &remote.options {
                if !secrets::is_secret_option(key, value) {
                    continue;
                }

                if value.is_empty() {
                    moves.push((index, key.clone(), None));
                    continue;
                }

                let mut reference = derived_ref(&remote.id, key);
                if taken.contains(&reference) {
                    reference = fresh_ref(&taken);
                }
                taken.insert(reference.clone());
                moves.push((index, key.clone(), Some((reference, value.clone()))));
            }
        }

        if moves.is_empty() {
            return Ok(false);
        }

        for (_, _, secret) in &moves {
            if let Some((reference, secret)) = secret {
                self.keyring.put(reference, secret)?;
            }
        }

        for (index, key, secret) in moves {
            let remote = &mut remotes[index];
            remote.options.remove(&key);
            match secret {
                Some((reference, _)) => remote.secret_refs.insert(key, reference),
                None => remote.secret_refs.remove(&key),
            };
        }

        Ok(true)
    }

    /// The remote as it will be saved, and the references whose secrets were
    /// written to the keyring for it. Each secret gets a fresh reference, so
    /// the one saved before keeps working until the new JSON is committed.
    /// `held` are the references saved for this remote before.
    fn sealed(
        &self,
        config: RemoteConfig,
        held: &HashMap<String, String>,
    ) -> Result<(SavedRemote, Vec<String>)> {
        let mut options = HashMap::new();
        let mut secret_refs = held.clone();
        let mut taken = held.values().cloned().collect::<HashSet<_>>();
        let mut secrets = Vec::new();

        for (key, value) in config.options {
            if !secrets::is_secret_option(&key, &value) {
                secret_refs.remove(&key);
                options.insert(key, value);
            } else if value.is_empty() {
                secret_refs.remove(&key);
            } else {
                let reference = fresh_ref(&taken);
                taken.insert(reference.clone());
                secret_refs.insert(key, reference.clone());
                secrets.push((reference, value));
            }
        }

        let written = self.put_all(secrets)?;
        let remote = SavedRemote {
            id: config.id,
            name: config.name,
            scheme: config.scheme,
            root: config.root,
            options,
            secret_refs,
        };
        Ok((remote, written))
    }

    /// Writes every secret to the keyring, or none: after a failure, those
    /// already written are removed again. Returns their references.
    fn put_all(&self, secrets: Vec<(String, String)>) -> Result<Vec<String>> {
        let mut written: Vec<String> = Vec::new();

        for (reference, secret) in secrets {
            if let Err(error) = self.keyring.put(&reference, &secret) {
                for reference in &written {
                    let _ = self.keyring.remove(reference);
                }
                return Err(error);
            }
            written.push(reference);
        }

        Ok(written)
    }

    /// The remote with each secret the keyring can give back.
    fn unsealed(&self, remote: SavedRemote) -> RemoteConfig {
        let SavedRemote {
            id,
            name,
            scheme,
            root,
            mut options,
            secret_refs,
        } = remote;

        for (key, reference) in secret_refs {
            if let Ok(Some(secret)) = self.keyring.get(&reference) {
                options.insert(key, secret);
            }
        }

        RemoteConfig {
            id,
            name,
            scheme,
            root,
            options,
        }
    }
}

/// The reference for a secret moved out of plain text: a hash of the remote
/// and the option, so a retried move reuses it.
fn derived_ref(remote_id: &str, key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(remote_id.as_bytes());
    hasher.update([0]);
    hasher.update(key.as_bytes());
    secret_ref(&hasher.finalize())
}

/// A random reference not in `taken`.
fn fresh_ref(taken: &HashSet<String>) -> String {
    loop {
        let reference = secret_ref(&rand::random::<[u8; 16]>());
        if !taken.contains(&reference) {
            return reference;
        }
    }
}

/// A keyring reference: `conn-` and the bytes in hex.
fn secret_ref(bytes: &[u8]) -> String {
    let hex = bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    format!("conn-{hex}")
}
