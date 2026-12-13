//! Data shared by every area: what an entry, a drive, a batch report and a
//! progress update look like on the wire.

mod batch;
mod drive;
mod entry;
mod progress;

pub use batch::{BatchReport, ItemError, ItemReport, ItemStatus};
pub use drive::{Drive, RemoteCaps, RemoteHealth, RemoteStatus};
pub use entry::{Entry, EntryDetails, EntryKind, Perms, Rwx};
pub use progress::Progress;
