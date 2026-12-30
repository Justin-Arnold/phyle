//! The local filesystem, reached directly ([`LocalFs`]) or as root through
//! sudo ([`Sudo`]), and the choice between the two.

pub mod local;
pub mod sudo;

#[cfg(test)]
pub(crate) mod scratch;
#[cfg(test)]
mod tests;

pub use local::LocalFs;
pub use sudo::Sudo;

use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::model::{Entry, EntryDetails};

/// The single-item operations that both [`LocalFs`] and [`Sudo`] carry out.
pub trait Backend {
    fn list(&self, path: &str) -> Result<Vec<Entry>>;
    fn details(&self, path: &str) -> Result<EntryDetails>;
    fn create_folder(&self, path: &str) -> Result<()>;
    fn create_file(&self, path: &str) -> Result<()>;
    fn chmod(&self, path: &str, mode: u32, recursive: bool) -> Result<()>;
    fn rename(&self, from: &str, to: &str) -> Result<()>;
    fn delete(&self, path: &str) -> Result<()>;
}

/// Runs `task` on the blocking thread pool, handing it a [`Sudo`] when a sudo
/// password is given and `None` when not.
pub async fn elevate<T, F>(sudo_password: Option<String>, task: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce(Option<Sudo>) -> Result<T> + Send + 'static,
{
    let sudo = sudo_password.map(Sudo::new);
    let failure = if sudo.is_some() {
        "Elevated file task failed"
    } else {
        "File task failed"
    };

    jobs::blocking_as(failure, None, move || task(sudo)).await
}

/// Runs `task` against [`Sudo`] when a sudo password is given, otherwise
/// against [`LocalFs`]; either way on the blocking thread pool.
pub async fn run<T, F>(sudo_password: Option<String>, task: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce(&dyn Backend) -> Result<T> + Send + 'static,
{
    elevate(sudo_password, move |sudo| match sudo {
        Some(sudo) => task(&sudo),
        None => task(&LocalFs),
    })
    .await
}

/// Runs `elevated` through sudo when a sudo password is given, otherwise
/// `local`; either way on the blocking thread pool.
pub async fn with_sudo<T, F, S>(sudo_password: Option<String>, local: F, elevated: S) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
    S: FnOnce(Sudo) -> Result<T> + Send + 'static,
{
    elevate(sudo_password, move |sudo| match sudo {
        Some(sudo) => elevated(sudo),
        None => local(),
    })
    .await
}

/// Never describe a folder as empty just because none of its names can
/// be represented on the UI's string-based interface.
fn unsupported_names() -> Error {
    Error::new(
        ErrorKind::InvalidPath,
        "This folder contains items, but their names aren't valid UTF-8. Phyle can't display them.",
    )
}

/// Puts a listing in the order the UI shows it: by kind (folders first), then
/// by name ignoring case, then by exact name.
pub(crate) fn sort_listing(entries: &mut [Entry]) {
    entries.sort_by_cached_key(|entry| {
        (
            entry.kind.order(),
            entry.name.to_lowercase(),
            entry.name.clone(),
        )
    });
}
