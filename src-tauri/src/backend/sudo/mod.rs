//! [`Sudo`]: the local filesystem reached as root, one `sudo -S` command per
//! operation, authenticated with the user's password.
//!
//! - `runner`: building a command, running it, and the error a failed run
//!   becomes.
//! - `parse`: reading what `find` and `stat` print.
//! - `ops`: listing, details, creating, chmod and delete.
//! - `script`: the staged copy or move, done in one shell script.
//! - `pack`: creating and extracting archives with the system's tools.

mod ops;
mod pack;
mod parse;
mod runner;
mod script;
#[cfg(test)]
mod tests;

use super::Backend;
use crate::error::Result;
use crate::model::{Entry, EntryDetails};

/// Filesystem operations run as root through `sudo`.
#[derive(Clone)]
pub struct Sudo {
    password: String,
}

impl Sudo {
    pub fn new(password: String) -> Self {
        Self { password }
    }
}

/// Each method is the inherent one of the same name.
impl Backend for Sudo {
    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        Sudo::list(self, path)
    }

    fn details(&self, path: &str) -> Result<EntryDetails> {
        Sudo::details(self, path)
    }

    fn create_folder(&self, path: &str) -> Result<()> {
        Sudo::create_folder(self, path)
    }

    fn create_file(&self, path: &str) -> Result<()> {
        Sudo::create_file(self, path)
    }

    fn chmod(&self, path: &str, mode: u32, recursive: bool) -> Result<()> {
        Sudo::chmod(self, path, mode, recursive)
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        Sudo::rename(self, from, to)
    }

    fn delete(&self, path: &str) -> Result<()> {
        Sudo::delete(self, path)
    }
}
