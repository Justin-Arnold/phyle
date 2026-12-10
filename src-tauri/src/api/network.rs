//! Commands for the servers found on the network.

use tauri::{AppHandle, State};

use crate::error::Result;
use crate::network::{self, Discovery, NetworkServer, ServiceKind};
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
    let announcing = app.clone();
    discovery.start(network::daemon, move || network::announce(&announcing))?;
    tauri::async_runtime::spawn(async move { network::learn_ssh_hosts(&app).await });
    Ok(discovery.list(&remotes.configs()?))
}

/// The address to connect to the found server `id`'s `kind` service at
/// `port` with: its `.local` name when this computer resolves it, so the
/// saved remote keeps working when the server's address changes; otherwise
/// its address. `None` once the server is gone.
#[tauri::command]
#[specta::specta]
pub async fn network_connect_address(
    id: String,
    kind: ServiceKind,
    port: u16,
    discovery: State<'_, Discovery>,
) -> Result<Option<String>> {
    Ok(network::connect_address(&discovery, &id, kind, port).await)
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
