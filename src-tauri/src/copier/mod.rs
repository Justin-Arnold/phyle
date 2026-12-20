//! The local copy and move engine.
//!
//! A batch is resolved and measured first (`plan`), then copied or moved one
//! item at a time (`walk`), or for a copy across worker threads (`parallel`).
//! Files copy by reflink, `copy_file_range` or a buffered loop (`file`).
//! Each item is written whole into a hidden stage beside its destination
//! and put in place by a rename only once complete (`stage`), so a
//! destination never shows an item half copied.

mod file;
mod left;
mod parallel;
mod plan;
mod progress;
mod stage;
mod symlink;
#[cfg(test)]
mod tests;
mod walk;

use std::fmt;
use std::path::Path;
use std::sync::Arc;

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
pub use stage::{output_prefix, output_stage, stage_name, stage_prefix};
pub(crate) use stage::{rename_no_replace, unstaged, StagedReplace};

/// One item to copy or move, with paths as the UI gives them.
#[derive(Debug, Clone)]
pub struct CopyItem {
    pub from: String,
    pub to: String,
    pub overwrite: bool,
    pub symlinks: Symlinks,
    /// The name of the item's stage, beside its destination: a job's own,
    /// from [`stage_name`]. Without one the stage gets a random name.
    pub stage: Option<String>,
    /// Told the stage's path just before it goes in place.
    pub placing: Option<Placing>,
}

/// What a job does just before an item's stage goes in place: it records
/// which inode the stage is, so Resume can tell the item at the destination
/// is the one this job put there. It's given the stage's path.
#[derive(Clone)]
pub struct Placing {
    record: Arc<dyn Fn(&Path) + Send + Sync>,
    pub(crate) guard: Option<MoveGuard>,
}

/// Check before committing and again before removing a cross-device
/// original, with the inode of its copy on the second call.
pub(crate) type MoveGuard = Arc<dyn Fn(Option<u64>) -> Result<()> + Send + Sync>;

impl Placing {
    pub fn new(record: impl Fn(&Path) + Send + Sync + 'static) -> Self {
        Self {
            record: Arc::new(record),
            guard: None,
        }
    }

    /// Tells `placing`, if there is one, that `stage` is about to go in
    /// place.
    fn before(placing: Option<&Self>, stage: &Path) {
        if let Some(placing) = placing {
            (placing.record)(stage);
        }
    }
}

impl fmt::Debug for Placing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Placing")
    }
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

/// Copies each item in turn, each into its stage and then into place. A
/// failed item doesn't stop the others; one failure is returned as it is,
/// several as one [`ErrorKind::Partial`]. A failed file is thrown away; a
/// folder some of whose contents failed is placed with the rest. A cancel
/// from `checkpoint` stops everything, and throws away the item it was on.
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
