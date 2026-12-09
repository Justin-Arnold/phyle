//! The desktop around the file manager: the system clipboard, folder
//! watching, git status, folder comparison, sizes on disk and the window.

pub mod clipboard;
pub mod compare;
pub mod git;
pub mod size;
pub mod watch;
pub mod window;
pub(crate) mod worker;

pub use watch::{FolderChanged, FolderWatch};
