//! Finds servers on the local network by mDNS (Bonjour), for the sidebar's
//! Network section. Phyle only asks: it advertises nothing and answers no
//! one, and it asks only while the section is on.

mod servers;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use mdns_sd::{instance_name_unescaped, ServiceDaemon, ServiceEvent};
use serde::Serialize;
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::Notify;

use crate::error::{Error, ErrorKind, Result};
use crate::events::emit;
use crate::remote::{RemoteConfig, Remotes};

pub use servers::{NetworkServer, NetworkService, Seen, Servers, ServiceKind};

/// The services looked for: SMB, and SSH for SFTP under both its names.
pub const SERVICE_TYPES: [&str; 3] = [
    "_smb._tcp.local.",
    "_sftp-ssh._tcp.local.",
    "_ssh._tcp.local.",
];

/// The least time between two reports of what's found, so a burst of
/// replies is one update.
const SETTLE: Duration = Duration::from_millis(250);

/// What's found, sent whenever it changes while Phyle is looking.
#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct NetworkChanged {
    pub servers: Vec<NetworkServer>,
}

/// Looks for servers while it's on.
#[derive(Default)]
pub struct Discovery {
    running: Mutex<Option<Running>>,
}

struct Running {
    daemon: ServiceDaemon,
    servers: Arc<Mutex<Servers>>,
    tasks: Vec<JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
        let _ = self.daemon.shutdown();
    }
}

impl Discovery {
    /// Starts looking with the daemon `daemon` makes, unless it's already
    /// looking. `changed` is called after what's found changes, at most
    /// once every [`SETTLE`].
    pub fn start(
        &self,
        daemon: impl FnOnce() -> Result<ServiceDaemon>,
        changed: impl Fn() + Send + Sync + 'static,
    ) -> Result<()> {
        let mut running = lock(&self.running);
        if running.is_some() {
            return Ok(());
        }

        let mut started = Running {
            daemon: daemon()?,
            servers: Arc::default(),
            tasks: Vec::new(),
        };
        let notify = Arc::new(Notify::new());
        for ty in SERVICE_TYPES {
            // Dropping `started` on an error shuts its daemon down.
            let events = started.daemon.browse(ty).map_err(unavailable)?;
            let servers = Arc::clone(&started.servers);
            let notify = Arc::clone(&notify);
            started.tasks.push(tauri::async_runtime::spawn(async move {
                while let Ok(event) = events.recv_async().await {
                    if let Some(seen) = seen(event) {
                        if lock(&servers).apply(seen) {
                            notify.notify_one();
                        }
                    }
                }
            }));
        }
        started.tasks.push(tauri::async_runtime::spawn(async move {
            loop {
                notify.notified().await;
                changed();
                tokio::time::sleep(SETTLE).await;
            }
        }));

        *running = Some(started);
        Ok(())
    }

    /// Stops looking and forgets what was found.
    pub fn stop(&self) {
        let running = lock(&self.running).take();
        drop(running);
    }

    pub fn is_looking(&self) -> bool {
        lock(&self.running).is_some()
    }

    /// What's found, each matched against the saved remotes `saved`.
    pub fn list(&self, saved: &[RemoteConfig]) -> Vec<NetworkServer> {
        match &*lock(&self.running) {
            Some(running) => lock(&running.servers).list(saved),
            None => Vec::new(),
        }
    }
}

/// The daemon Phyle looks with: on mDNS's own port, on every interface.
pub fn daemon() -> Result<ServiceDaemon> {
    ServiceDaemon::new().map_err(unavailable)
}

/// Sends what's found now to the UI.
pub fn announce<R: Runtime>(app: &AppHandle<R>) {
    let configs = app.state::<Remotes>().configs().unwrap_or_default();
    let servers = app.state::<Discovery>().list(&configs);
    emit(app, NetworkChanged { servers });
}

/// What an mDNS event means here, if anything.
fn seen(event: ServiceEvent) -> Option<Seen> {
    match event {
        ServiceEvent::ServiceResolved(service) => Some(Seen::Resolved {
            kind: ServiceKind::of_type(&service.ty_domain)?,
            name: instance_name_unescaped(&service.fullname),
            host: service.host.clone(),
            port: service.port,
            addresses: service
                .addresses
                .iter()
                .map(|address| address.to_ip_addr())
                .collect(),
            instance: service.fullname,
        }),
        ServiceEvent::ServiceRemoved(_, instance) => Some(Seen::Removed { instance }),
        _ => None,
    }
}

fn unavailable(error: mdns_sd::Error) -> Error {
    Error::new(
        ErrorKind::Io,
        format!("Phyle can't look for servers on the network: {error}"),
    )
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
