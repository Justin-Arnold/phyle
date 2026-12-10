//! The desktop around the file manager: the system clipboard, folder
//! watching, git status, folder comparison, sizes on disk, the window, one
//! Phyle per data folder, and the desktop's window-button layout.

pub mod buttons;
pub mod clipboard;
pub mod compare;
pub mod git;
pub mod instance;
pub mod quit;
pub mod size;
pub mod watch;
pub mod window;
pub(crate) mod worker;

pub use buttons::ButtonLayoutChanged;
pub use quit::{QuitAsked, QuitGate};
pub use watch::{FolderChanged, FolderWatch};
