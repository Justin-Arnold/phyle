//! The local copy and move engine.
//!
//! A batch is resolved and measured first (`plan`), then copied or moved one
//! item at a time (`walk`), or for a copy across worker threads (`parallel`).
//! Files copy by reflink, `copy_file_range` or a buffered loop (`file`); a
//! replacement is written beside its destination and put over it by a
//! rename only once complete (`stage`).

mod file;
mod parallel;
mod plan;
mod progress;
mod stage;
mod symlink;
#[cfg(test)]
mod tests;
mod walk;

use std::path::Path;

use serde::Deserialize;

use crate::error::{Error, ErrorKind, Result};
use crate::model::Progress;

pub use parallel::copy_parallel;

/// What copying `path` moves: its bytes and its entries, the item itself
/// included. Below the top, what can't be read is skipped, so it's an
/// estimate. `checkpoint` runs before each entry, so counting can stop.
pub fn size_of<C>(path: &Path, symlinks: Symlinks, mut checkpoint: C) -> Result<(u64, u64)>
where
    C: FnMut(Option<&Path>) -> Result<()>,
{
    let size = plan::measure(
        path,
        symlinks,
        &mut std::collections::HashSet::new(),
        &mut checkpoint,
    )?;
    Ok((size.bytes, size.entries))
}
pub(crate) use stage::{rename_no_replace, StagedReplace};

/// One item to copy or move, with paths as the UI gives them.
#[derive(Debug, Clone)]
pub struct CopyItem {
    pub from: String,
    pub to: String,
    pub overwrite: bool,
    pub symlinks: Symlinks,
}

/// What a copy does with a symlink: copy the link itself, or what it points
/// to.
#[derive(Debug, Clone, Copy, Default, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum Symlinks {
    #[default]
    Preserve,
    Follow,
}

/// Copies each item in turn. A failed item doesn't stop the others; one
/// failure is returned as it is, several as one [`ErrorKind::Partial`]. A
/// cancel from `checkpoint` stops everything.
pub fn copy_all<F, C>(items: &[CopyItem], on_progress: F, checkpoint: C) -> Result<()>
where
    F: FnMut(Progress),
    C: FnMut(Option<&Path>) -> Result<()>,
{
    walk::run(walk::Action::Copy, items, on_progress, checkpoint)
}

/// Moves each item in turn, like [`copy_all`]. An item moves by rename, or
/// across devices by a complete copy before its source is removed, so a
/// failed item keeps its source.
pub fn move_all<F, C>(items: &[CopyItem], on_progress: F, checkpoint: C) -> Result<()>
where
    F: FnMut(Progress),
    C: FnMut(Option<&Path>) -> Result<()>,
{
    walk::run(walk::Action::Move, items, on_progress, checkpoint)
}

fn is_cancel(error: &Error) -> bool {
    error.kind == ErrorKind::Cancelled
}

/// The result of a batch from the failures it collected: success when there
/// are none, the failure itself when there is one (so its kind still drives
/// a sudo retry), else one [`ErrorKind::Partial`] naming the first.
fn settle(mut failures: Vec<Error>) -> Result<()> {
    match failures.len() {
        0 => Ok(()),
        1 => Err(failures.remove(0)),
        count => {
            let first = failures.remove(0);
            Err(Error::new(
                ErrorKind::Partial,
                format!(
                    "{count} items could not be completed. First error: {}",
                    first.message
                ),
            )
            .with_path(first.path))
        }
    }
}
