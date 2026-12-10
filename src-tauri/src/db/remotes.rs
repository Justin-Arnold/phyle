//! Saved remotes. Their settings are JSON in `meta`, but each secret option
//! goes to the keyring, the JSON keeping a reference to it, and a reference
//! no longer used waits in `secret_cleanup` until the keyring lets it go.

use std::collections::{BTreeSet, HashMap, HashSet};

use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::query::{get_json, put_json, query_all, with_tx, Context, Slot, Sql};
use super::{location, now_millis, secrets, Db};
use crate::error::Result;
use crate::remote::{RemoteConfig, RemoteSettings};

/// The SFTP option naming the key file to sign in with.
const KEY_FILE: &str = "key";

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

        // A keyring failure leaves `remotes` and the keyring untouched; a
        // database failure takes the secrets just written back out.
        let sealed = self.seal_plain_secrets(&mut remotes).unwrap_or_default();
        if !sealed.is_empty() {
            if self.write_remotes(&remotes, &HashSet::new()).is_ok() {
                self.vacuum();
            } else {
                self.remove_secrets(&sealed);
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

        // A repeated id is saved once: the first is the one that's live, and
        // every copy's secrets that the new one doesn't keep are dropped.
        let held = remotes
            .iter()
            .find(|remote| remote.id == config.id)
            .map(|remote| remote.secret_refs.clone())
            .unwrap_or_default();
        let before = refs_of(&remotes, &config.id);
        let (sealed, mut written) = match self.sealed(config, &held) {
            Ok(sealed) => sealed,
            Err(error) => {
                self.remove_secrets(&sealed_plain);
                return Err(error);
            }
        };
        remotes.retain(|remote| remote.id != sealed.id);
        remotes.push(sealed);
        remotes.sort_by_key(|remote| remote.name.to_lowercase());
        let stale = unused(&remotes, before);

        if let Err(error) = self.write_remotes(&remotes, &stale) {
            written.extend(sealed_plain);
            self.remove_secrets(&written);
            return Err(error);
        }

        if !sealed_plain.is_empty() {
            self.vacuum();
        }
        self.sweep_secrets();
        Ok(())
    }

    /// Forgets a saved remote, with the favourites, recent places and tags
    /// on it, all in one transaction, and queues its secrets for removal.
    /// False if no saved remote has the id.
    pub fn delete_remote(&self, id: &str) -> Result<bool> {
        let mut remotes = self.saved_remotes()?;
        // Every remote with the id goes, and so do all their secrets.
        let held = refs_of(&remotes, id);

        let before = remotes.len();
        remotes.retain(|remote| remote.id != id);
        let removed = remotes.len() != before;
        let dropped = unused(&remotes, held);
        let on = On::remote(id);

        self.run(|conn| {
            with_tx(conn, "Unable to remove the remote", |tx| {
                if removed {
                    write_remotes_in(tx, &remotes, &dropped)?;
                }
                for table in DEPENDENT_TABLES {
                    tx.execute(&on.delete(table), on.params())
                        .ctx("Unable to remove what was kept of the remote")?;
                }
                Ok(())
            })
        })?;

        if let Ok(mut tags) = self.tags.lock() {
            tags.retain(|path, _| !on.holds(path));
        }
        self.sweep_secrets();
        Ok(removed)
    }

    /// How many favourites, recent places and tags are on the remote `id`.
    pub fn remote_dependents(&self, id: &str) -> Result<RemoteDependents> {
        let on = On::remote(id);
        self.run(|conn| {
            let count = |table: &str| -> Sql<u32> {
                conn.query_row(&on.count(table), on.params(), |row| row.get(0))
                    .ctx("Unable to count what's kept of the remote")
            };
            Ok(RemoteDependents {
                favorites: count("bookmarks")?,
                recents: count("recents")?,
                tags: count("tags")?,
            })
        })
    }

    /// Whether a remote with the id `id` is saved.
    pub fn has_remote(&self, id: &str) -> Result<bool> {
        Ok(self.saved_remotes()?.iter().any(|remote| remote.id == id))
    }

    /// The saved remote `id`, with the secrets the keyring gives back.
    pub fn remote_config(&self, id: &str) -> Result<Option<RemoteConfig>> {
        Ok(self
            .saved_remotes()?
            .into_iter()
            .find(|remote| remote.id == id)
            .map(|remote| self.unsealed(remote)))
    }

    /// The saved remote `id`'s settings for editing: every secret left out,
    /// and named in `secrets` instead. An SFTP key file's path is kept in
    /// the keyring like a secret, but it's a path, so it's given.
    pub fn remote_settings(&self, id: &str) -> Result<Option<RemoteSettings>> {
        let Some(saved) = self
            .saved_remotes()?
            .into_iter()
            .find(|remote| remote.id == id)
        else {
            return Ok(None);
        };
        let mut secrets: BTreeSet<String> = saved.secret_refs.keys().cloned().collect();
        let mut options = HashMap::new();
        for (key, value) in saved.options {
            if secrets::is_secret_option(&key, &value) {
                secrets.insert(key);
            } else {
                options.insert(key, value);
            }
        }
        if saved.scheme.eq_ignore_ascii_case("sftp") {
            let key_file = saved
                .secret_refs
                .get(KEY_FILE)
                .and_then(|reference| self.keyring.get(reference).ok().flatten());
            if let Some(path) = key_file {
                secrets.remove(KEY_FILE);
                options.insert(KEY_FILE.to_string(), path);
            }
        }
        Ok(Some(RemoteSettings {
            id: saved.id,
            name: saved.name,
            scheme: saved.scheme,
            root: saved.root,
            options,
            secrets: secrets.into_iter().collect(),
        }))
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
                write_remotes_in(tx, remotes, stale)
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
    /// written before any remote changes, and a keyring failure removes the
    /// ones already written, so the remotes and the keyring stay as they
    /// were. The references written, so a caller whose own save then fails
    /// can remove them too.
    fn seal_plain_secrets(&self, remotes: &mut [SavedRemote]) -> Result<Vec<String>> {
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
            return Ok(Vec::new());
        }

        let written = self.put_all(
            moves
                .iter()
                .filter_map(|(_, _, secret)| secret.clone())
                .collect(),
        )?;

        for (index, key, secret) in moves {
            let remote = &mut remotes[index];
            remote.options.remove(&key);
            match secret {
                Some((reference, _)) => remote.secret_refs.insert(key, reference),
                None => remote.secret_refs.remove(&key),
            };
        }

        Ok(written)
    }

    /// Removes secrets just written, after the save they were for failed.
    fn remove_secrets(&self, references: &[String]) {
        for reference in references {
            let _ = self.keyring.remove(reference);
        }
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

/// Saves `remotes` and queues the `stale` secret references for removal
/// from the keyring, in the transaction `tx`.
fn write_remotes_in(tx: &Connection, remotes: &[SavedRemote], stale: &HashSet<String>) -> Sql<()> {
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
}

/// What's kept of a remote that goes with it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct RemoteDependents {
    pub favorites: u32,
    pub recents: u32,
    pub tags: u32,
}

/// The tables whose rows on a remote go with it, each keyed by `path`.
const DEPENDENT_TABLES: [&str; 3] = ["bookmarks", "recents", "tags"];

/// The paths on one remote: its top, `remote://<id>` (favourites are kept
/// without a trailing slash), and everything under `remote://<id>/`. Matched
/// exactly rather than with `LIKE`, where `_`, allowed in ids, matches any
/// character.
struct On {
    top: String,
    under: String,
}

impl On {
    fn remote(id: &str) -> Self {
        let top = format!("remote://{id}");
        Self {
            under: format!("{top}/"),
            top,
        }
    }

    const WHERE: &'static str = "path = ?1 OR substr(path, 1, ?3) = ?2";

    fn params(&self) -> (&str, &str, i64) {
        // Ids are ASCII, so characters and bytes agree.
        (&self.top, &self.under, self.under.len() as i64)
    }

    fn delete(&self, table: &str) -> String {
        format!("DELETE FROM {table} WHERE {}", Self::WHERE)
    }

    fn count(&self, table: &str) -> String {
        format!("SELECT COUNT(*) FROM {table} WHERE {}", Self::WHERE)
    }

    fn holds(&self, path: &str) -> bool {
        path == self.top || path.starts_with(&self.under)
    }
}

/// The secret references every saved remote with `id` holds.
fn refs_of(remotes: &[SavedRemote], id: &str) -> HashSet<String> {
    remotes
        .iter()
        .filter(|remote| remote.id == id)
        .flat_map(|remote| remote.secret_refs.values().cloned())
        .collect()
}

/// Those of `references` that no remote in `remotes` holds any more.
fn unused(remotes: &[SavedRemote], mut references: HashSet<String>) -> HashSet<String> {
    for remote in remotes {
        for reference in remote.secret_refs.values() {
            references.remove(reference);
        }
    }
    references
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
