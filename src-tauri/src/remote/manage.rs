//! Adding, editing, removing and testing remotes, and releasing the ones no
//! open tab uses.

use std::collections::{BTreeMap, HashSet};

use crate::db::{is_secret_option, Db, RemoteDependents};
use crate::error::{Error, ErrorKind, Result};
use crate::jobs::Queue;
use crate::launch::EditSync;
use crate::model::RemoteStatus;
use crate::preview::MediaServer;
use crate::provider::registry::{self, same_connection};
use crate::provider::smb::is_smb_scheme;
use crate::provider::Role;
use crate::remote::health::retain_live_options;
use crate::remote::{
    RemoteChanges, RemoteConfig, RemoteInfo, RemoteRelease, RemoteSettings, Remotes,
};

/// What else holds on to a remote: jobs, media streams and files opened
/// from it.
pub struct Around<'a> {
    pub queue: &'a Queue,
    pub media: &'a MediaServer,
    pub edit_sync: &'a EditSync,
}

/// Adds a new remote: checks its connection, registers it and saves it,
/// keeping the connection the check made. A remote whose id is taken is
/// refused before anything connects.
pub async fn add(remotes: &Remotes, store: &Db, config: RemoteConfig) -> Result<RemoteInfo> {
    if remotes.config(&config.id).is_ok() || store.has_remote(&config.id)? {
        return Err(Error::new(
            ErrorKind::RemoteExists,
            format!("A remote with the id “{}” is already saved.", config.id),
        ));
    }
    remotes.allow_asking(&config.id);
    save(remotes, store, config).await
}

/// The saved remote `id`'s settings for editing, without its secrets.
pub fn get(store: &Db, id: &str) -> Result<RemoteSettings> {
    store.remote_settings(id)?.ok_or_else(|| not_saved(id))
}

/// How many favourites, recent places and tags go with the remote `id`.
pub fn dependents(store: &Db, id: &str) -> Result<RemoteDependents> {
    store.remote_dependents(id)
}

/// Edits the saved remote `id`.
///
/// A new name alone is saved at once, and the live connection kept. Any
/// other edit is refused while a job on the remote runs, or, when the remote
/// is to point at another place, while one is queued or paused. It connects
/// and checks the new settings first, and changes nothing if that fails.
/// Then, with no job able to start meanwhile, it saves the settings and puts
/// them live with the connection just checked. Interrupted jobs on a remote
/// that now points elsewhere can't resume, and files opened from it are no
/// longer synced back.
pub async fn update(
    remotes: &Remotes,
    store: &Db,
    around: &Around<'_>,
    id: &str,
    changes: RemoteChanges,
) -> Result<RemoteInfo> {
    // As saved, since a keyring locked at start may have left the live
    // settings without their secrets; live secrets fill in for any the
    // keyring can't give now.
    let mut current = store.remote_config(id)?.ok_or_else(|| not_saved(id))?;
    remotes.allow_asking(id);
    if let Ok(live) = remotes.config(id) {
        retain_live_options(&mut current, live);
    }
    let next = merged(&current, &changes);
    next.validate()?;
    let saving = for_saving(&current, &next, &changes.clear);

    if same_connection(&current, &next) {
        store.save_remote(saving)?;
        remotes.register(next)?;
        return info_of(remotes, id);
    }

    let elsewhere = points_elsewhere(&current, &next);
    around.queue.remote_free(id, elsewhere)?;
    let conn = registry::open(&next, remotes.host_keys().clone(), remotes.asker()).await?;
    if let Err(error) = conn.for_role(Role::Browse).check().await {
        registry::drop_later(Some(conn));
        return Err(error);
    }
    let kept = conn.clone();
    let swapped = around.queue.while_remote_free(id, elsewhere, || {
        store.save_remote(saving)?;
        remotes.replace(next, kept)
    });
    if let Err(error) = swapped {
        registry::drop_later(Some(conn));
        return Err(error);
    }

    remotes.record_health(id, RemoteStatus::Connected, None);
    let _ = around
        .media
        .release_remotes(&HashSet::from([id.to_string()]));
    if elsewhere {
        around.edit_sync.forget_remote(id);
        around.queue.unresume_on(id);
    }
    info_of(remotes, id)
}

/// `current` with `changes` made.
fn merged(current: &RemoteConfig, changes: &RemoteChanges) -> RemoteConfig {
    let mut next = current.clone();
    next.name = changes.name.trim().to_string();
    next.root = changes
        .root
        .as_deref()
        .map(str::trim)
        .filter(|root| !root.is_empty())
        .map(str::to_string);
    for (key, value) in &changes.options {
        next.options.insert(key.clone(), value.clone());
    }
    for key in &changes.clear {
        next.options.remove(key);
    }
    next
}

/// `next` as it's handed to the database: secrets that didn't change are
/// left out, so their keyring entries are kept as they are, and cleared
/// ones are empty, which removes them.
fn for_saving(current: &RemoteConfig, next: &RemoteConfig, clear: &[String]) -> RemoteConfig {
    let mut saving = next.clone();
    for (key, value) in &next.options {
        if is_secret_option(key, value) && current.options.get(key) == Some(value) {
            saving.options.remove(key);
        }
    }
    // A secret the keyring couldn't give back isn't in `current`, so its
    // name says whether it is one.
    for key in clear {
        let value = current.options.get(key).map_or("", String::as_str);
        if is_secret_option(key, value) {
            saving.options.insert(key.clone(), String::new());
        }
    }
    saving
}

/// Whether `next` points the remote at another place than `current`: a
/// different root, or any setting but a secret changed (the server, port,
/// share, user, bucket and so on).
fn points_elsewhere(current: &RemoteConfig, next: &RemoteConfig) -> bool {
    let place = |config: &RemoteConfig| -> BTreeMap<String, String> {
        config
            .options
            .iter()
            .filter(|(key, value)| !is_secret_option(key, value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    };
    current.root != next.root || place(current) != place(next)
}

fn info_of(remotes: &Remotes, id: &str) -> Result<RemoteInfo> {
    remotes
        .list()?
        .into_iter()
        .find(|remote| remote.id == id)
        .ok_or_else(gone)
}

fn not_saved(id: &str) -> Error {
    Error::new(
        ErrorKind::RemoteConfig,
        format!("No remote with the id “{id}” is saved."),
    )
}

/// Checks the connection to a new remote, registers it and saves it,
/// keeping the connection the check made. An OpenDAL remote no open tab
/// uses is released again after the check.
async fn save(remotes: &Remotes, store: &Db, config: RemoteConfig) -> Result<RemoteInfo> {
    let checked = remotes.check_new(&config).await?;
    let added_id = config.id.clone();
    let info = remotes.register(config.clone())?;
    if let Some(conn) = checked {
        remotes.adopt(&config, conn);
    }
    remotes.record_health(&info.id, RemoteStatus::Connected, None);
    let info = remotes
        .list()?
        .into_iter()
        .find(|remote| remote.id == info.id)
        .unwrap_or(info);

    if let Err(error) = store.save_remote(config) {
        let _ = remotes.remove(&info.id);
        return Err(error);
    }

    release_inactive_remote_after_check(remotes, &added_id).await?;
    Ok(remotes
        .list()?
        .into_iter()
        .find(|remote| remote.id == added_id)
        .unwrap_or(info))
}

/// Forgets a remote, saved and live, with its favourites, recent places and
/// tags, and drops its connection. Refused while a job on it runs.
/// Interrupted jobs on it can't resume any more, and files opened from it
/// are no longer synced back. True when the remote was known.
pub async fn delete(remotes: &Remotes, store: &Db, around: &Around<'_>, id: &str) -> Result<bool> {
    let removed = around.queue.while_remote_free(id, false, || {
        let saved = store.delete_remote(id)?;
        let live = remotes.remove(id)?;
        Ok(saved || live)
    })?;
    let _ = around
        .media
        .release_remotes(&HashSet::from([id.to_string()]));
    around.edit_sync.forget_remote(id);
    around.queue.unresume_on(id);
    Ok(removed)
}

/// Checks the connection to a saved remote, reloading its saved settings
/// first so credentials work as soon as the keyring unlocks.
pub async fn test(remotes: &Remotes, store: &Db, id: String) -> Result<RemoteInfo> {
    // Checking on purpose is signing in on purpose: it may ask again.
    remotes.allow_asking(&id);
    // A desktop credential store can be locked while Phyle starts. Reload the
    // persisted config before an explicit/periodic health check so credentials
    // become usable as soon as the user unlocks the keyring, without requiring
    // an application restart. A still-locked keyring simply yields the same
    // safe, credential-free config that was loaded during startup.
    if let Some(mut config) = store
        .remote_configs()?
        .into_iter()
        .find(|config| config.id == id)
    {
        // Do not discard credentials that are already live merely because the
        // keyring became temporarily unavailable after startup. A later
        // successful load replaces these values normally.
        if let Ok(current) = remotes.config(&id) {
            retain_live_options(&mut config, current);
        }

        remotes.register(config)?;
    }

    remotes.config(&id)?;
    remotes.check_now(&id).await;
    remotes
        .list()?
        .into_iter()
        .find(|remote| remote.id == id)
        .ok_or_else(gone)
}

fn gone() -> crate::error::Error {
    crate::error::Error::new(
        crate::error::ErrorKind::RemoteConfig,
        "The remote was removed while it was checked.",
    )
}

/// Marks the remotes open tabs use, and drops the connections of the ones
/// that are no longer used.
pub async fn set_open(
    remotes: &Remotes,
    media_state: &MediaServer,
    ids: Vec<String>,
) -> Result<Vec<RemoteRelease>> {
    let active_ids = ids
        .into_iter()
        .map(|id| id.trim().to_string())
        .filter(|id| !id.is_empty())
        .collect::<HashSet<_>>();
    let released_configs = remotes.set_active_ids(active_ids)?;

    if released_configs.is_empty() {
        return Ok(Vec::new());
    }

    let released_ids = released_configs
        .iter()
        .map(|config| config.id.clone())
        .collect::<HashSet<_>>();
    media_state.release_remotes(&released_ids)?;

    let mut results = Vec::new();
    for config in released_configs {
        remotes.mark_closed(&config.id, "No open tab or job uses it.");
        results.push(RemoteRelease {
            id: config.id,
            released: true,
            message: None,
        });
    }
    Ok(results)
}

async fn release_inactive_remote_after_check(remotes: &Remotes, id: &str) -> Result<()> {
    if remotes.is_active(id)? {
        return Ok(());
    }

    let config = remotes.config(id)?;
    // Keeping an SFTP or SMB connection spares a second login, and for SFTP a
    // second approval in the SSH agent, when the remote is opened. Unused,
    // it's dropped after a few minutes.
    if config.scheme.eq_ignore_ascii_case("sftp") || is_smb_scheme(&config.scheme) {
        return Ok(());
    }
    remotes.drop_connection(id);
    remotes.mark_idle(id, "Checked, and closed since no open tab or job uses it.");
    Ok(())
}

#[cfg(test)]
mod tests;
