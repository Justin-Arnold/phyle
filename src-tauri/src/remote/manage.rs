//! Saving, deleting and testing remotes, and releasing the ones no open tab
//! uses.

use std::collections::HashSet;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::Db;
use crate::error::Result;
use crate::model::RemoteHealth;
use crate::preview::MediaServer;
use crate::provider::smb::is_smb_scheme;
use crate::remote::{RemoteConfig, RemoteInfo, RemoteRelease, Remotes};

/// Checks the connection to a new or changed remote, registers it and saves
/// it, keeping the connection the check made. An OpenDAL remote no open tab
/// uses is released again after the check.
pub async fn save(remotes: &Remotes, store: &Db, config: RemoteConfig) -> Result<RemoteInfo> {
    let checked = remotes.check_new(&config).await?;
    let added_id = config.id.clone();
    let info = remotes.register(config.clone())?;
    if let Some(conn) = checked {
        remotes.adopt(&config, conn);
    }
    remotes.set_health(
        &info.id,
        RemoteHealth {
            status: "connected".to_string(),
            message: None,
            checked_at: Some(
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            ),
        },
    )?;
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

/// Drops a remote's connection and forgets it, live and saved. True when
/// either knew it.
pub async fn delete(
    remotes: &Remotes,
    media_state: &MediaServer,
    store: &Db,
    id: String,
) -> Result<bool> {
    remotes.drop_connection(&id);
    let remote_ids = HashSet::from([id.clone()]);
    let _ = media_state.release_remotes(&remote_ids);

    let removed_live = remotes.remove(&id)?;
    let removed_saved = store.delete_remote(&id)?;
    Ok(removed_live || removed_saved)
}

/// Checks the connection to a saved remote, reloading its saved settings
/// first so credentials work as soon as the keyring unlocks.
pub async fn test(remotes: &Remotes, store: &Db, id: String) -> Result<RemoteInfo> {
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
            retain_live_remote_options(&mut config, current);
        }

        remotes.register(config)?;
    }

    let info = remotes.check_health(&id).await?;
    if info.health.status == "connected" {
        release_inactive_remote_after_check(remotes, &id).await?;
    }

    Ok(remotes
        .list()?
        .into_iter()
        .find(|remote| remote.id == id)
        .unwrap_or(info))
}

fn retain_live_remote_options(config: &mut RemoteConfig, current: RemoteConfig) {
    for (key, value) in current.options {
        config.options.entry(key).or_insert(value);
    }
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
    let active_ids_for_health = active_ids.clone();
    let released_configs = remotes.set_active_ids(active_ids)?;

    for id in active_ids_for_health {
        if remotes.health_for(&id)?.status == "idle" {
            remotes.set_health(
                &id,
                RemoteHealth {
                    status: "connected".to_string(),
                    message: None,
                    checked_at: Some(
                        SystemTime::now()
                            .duration_since(UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs(),
                    ),
                },
            )?;
        }
    }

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
        remotes.mark_idle(
            &config.id,
            "No open tabs are using this remote volume.".to_string(),
        )?;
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
    remotes.mark_idle(
        id,
        "Connection checked and released because no open tabs are using this remote volume.",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn remote_with_options(options: &[(&str, &str)]) -> RemoteConfig {
        RemoteConfig {
            id: "remote".to_string(),
            name: "Remote".to_string(),
            scheme: "webdav".to_string(),
            root: None,
            options: options
                .iter()
                .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
                .collect(),
        }
    }

    #[test]
    fn credential_refresh_retains_options_missing_from_a_locked_keyring() {
        let mut persisted = remote_with_options(&[("endpoint", "https://dav.test")]);
        let current = remote_with_options(&[("password", "already-loaded")]);

        retain_live_remote_options(&mut persisted, current);

        assert_eq!(
            persisted.options.get("password").map(String::as_str),
            Some("already-loaded")
        );
    }

    #[test]
    fn credential_refresh_prefers_newly_loaded_values() {
        let mut persisted = remote_with_options(&[("password", "newly-loaded")]);
        let current = remote_with_options(&[("password", "stale")]);

        retain_live_remote_options(&mut persisted, current);

        assert_eq!(
            persisted.options.get("password").map(String::as_str),
            Some("newly-loaded")
        );
    }
}
