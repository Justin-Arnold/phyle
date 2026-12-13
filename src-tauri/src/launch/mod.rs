//! Opening items outside Phyle: in their default app or a chosen one, in an
//! editor, with a custom tool, in the system file manager, or in a terminal.
//! A file opened from a remote is synced back to it when saved.

mod apps;
mod desktop_entry;
mod edit_sync;
mod file_types;
pub mod open;
pub mod terminal;
mod tokenize;
pub mod tools;
mod xdg;

pub use apps::AppChoices;
pub use edit_sync::{EditSync, EditSyncDone, EditSyncFailed, SyncReport};
