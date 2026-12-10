//! Commands for the servers found on the network.

use tauri::{AppHandle, State};

use crate::error::Result;
use crate::network::{self, Discovery, NetworkServer};
use crate::remote::Remotes;

/// Starts or stops looking for servers, giving what's found so far. While
/// it looks, `network:changed` reports what's found as it changes.
#[tauri::command]
#[specta::specta]
pub async fn network_browse(
    on: bool,
    app: AppHandle,
    discovery: State<'_, Discovery>,
    remotes: State<'_, Remotes>,
) -> Result<Vec<NetworkServer>> {
    if !on {
        discovery.stop();
        return Ok(Vec::new());
    }
    discovery.start(network::daemon, move || network::announce(&app))?;
    Ok(discovery.list(&remotes.configs()?))
}

/// What's found now, matched against the remotes as they are now.
#[tauri::command]
#[specta::specta]
pub fn network_servers(
    discovery: State<'_, Discovery>,
    remotes: State<'_, Remotes>,
) -> Result<Vec<NetworkServer>> {
    Ok(discovery.list(&remotes.configs()?))
}
