//! [`Sudo`]: the local filesystem reached as root, one `sudo -S` command per
//! operation, authenticated with the user's password.
//!
//! - `runner`: building a command, running it, and the error a failed run
//!   becomes.
//! - `parse`: reading what `find` and `stat` print.
//! - `ops`: listing, details, creating, chmod and delete.
//! - `script`: the shell scripts a cancel can stop: the staged copy or
//!   move, a watched command, and an archive written beside its destination.
//! - `pack`: creating and extracting archives with the system's tools.

mod ops;
mod pack;
mod parse;
mod runner;
mod script;
#[cfg(test)]
mod tests;

use std::ffi::OsString;
use std::sync::Arc;

use super::Backend;
use crate::error::Result;
use crate::jobs::Control;
use crate::model::{Entry, EntryDetails};

/// Filesystem operations run as root through `sudo`.
#[derive(Clone)]
pub struct Sudo {
    password: String,
    /// The control of the job these operations run for, whose cancel stops
    /// the scripts that can be stopped.
    stop: Option<Arc<Control>>,
    /// The program run as `sudo`: `sudo` itself, or a stand-in in tests.
    program: OsString,
}

impl Sudo {
    pub fn new(password: String) -> Self {
        Self {
            password,
            stop: None,
            program: OsString::from("sudo"),
        }
    }

    /// These operations, stopped by a cancel of the job `control` belongs
    /// to.
    pub fn stopped_by(mut self, control: Option<Arc<Control>>) -> Self {
        self.stop = control;
        self
    }

    /// These operations, run through `program` in place of `sudo`.
    #[cfg(test)]
    pub(crate) fn through(mut self, program: impl Into<OsString>) -> Self {
        self.program = program.into();
        self
    }

    fn cancelled(&self) -> bool {
        self.stop
            .as_ref()
            .is_some_and(|control| control.is_cancelled())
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
