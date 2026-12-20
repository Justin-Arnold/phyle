//! Opening items outside Phyle: in their default app or a chosen one, in an
//! editor, with a custom tool, in the system file manager, or in a terminal.
//! A file opened from a remote is synced back to it when saved.

mod apps;
pub mod capture;
pub(crate) mod desktop_entry;
mod edit_sync;
mod file_types;
pub mod icons;
pub mod open;
pub mod terminal;
mod tokenize;
pub mod tools;

pub use apps::AppChoices;
pub use edit_sync::{EditSync, EditSyncDone, EditSyncFailed, SyncReport};

/// Upgrade legacy defaults when the desktop owns the store. Most starts
/// need no scan of installed applications.
pub(crate) fn upgrade_defaults(store: &crate::db::Db) -> crate::error::Result<()> {
    let installed = std::cell::OnceCell::new();
    store.merge_default_apps(file_types::FileType::preference_key, |id| {
        installed
            .get_or_init(desktop_entry::DesktopEntry::installed)
            .iter()
            .any(|entry| entry.id == id)
    })
}
