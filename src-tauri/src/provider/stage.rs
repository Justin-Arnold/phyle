//! Writing a file onto a provider so a failure never leaves a broken file in
//! place of a good one.
//!
//! A new file is written in place, refused by the service when it can if
//! something appears there first. A file that replaces another is written to
//! a hidden file beside it, checked, and only then renamed over the old one;
//! until that rename the old file is untouched, and any failure removes the
//! stage file. A job's item names its stage, so the job can find it; other
//! writes use `.phyle-stage-<32 hex>`.

use std::time::SystemTime;

use bytes::Bytes;

use super::Provider;
use crate::error::{Error, ErrorKind, Result};

/// How many stage names a replace tries before giving up.
const STAGE_ATTEMPTS: usize = 8;

/// The points in a write where a test, or later a job, can stop it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Point {
    /// Before each chunk is written.
    Write,
    /// Before the file is closed.
    Close,
    /// After a staged file is checked, before it replaces the old one.
    Commit,
}

/// A file being written to `target`, directly or through a stage file.
pub struct Staged {
    writer: Box<dyn super::WriteFile>,
    stage: Option<String>,
    target: String,
    /// The modified time to give the file once it's written.
    modified: Option<SystemTime>,
}

/// Opens `target` on `provider` for writing. With `replace`, the file is
/// staged, under `name` when given, and renamed over whatever is there;
/// without it, the write is refused when the service can tell something is
/// already there.
pub async fn open(
    provider: &dyn Provider,
    target: &str,
    replace: bool,
    name: Option<&str>,
) -> Result<Staged> {
    let uri = provider.uri(target);

    if !replace {
        let writer = provider
            .open_write(target, true)
            .await
            .map_err(|error| error.at(&uri))?;
        return Ok(Staged {
            writer,
            stage: None,
            target: target.to_string(),
            modified: None,
        });
    }

    let caps = provider.caps();
    if !caps.rename {
        let detail = if caps.copy {
            "The provider advertises server-side copy, but OpenDAL does not guarantee that replacing an existing object by copy is atomic."
        } else {
            "The provider advertises neither remote rename nor another atomic replacement operation."
        };
        return Err(Error::new(
            ErrorKind::Unsupported,
            format!(
                "This remote cannot safely replace an existing file. {detail} The original file was left untouched."
            ),
        )
        .at(uri));
    }

    if let Some(name) = name {
        // Only the job a name belongs to writes there: one left behind was
        // its own earlier run's.
        let stage = beside(target, name);
        if matches!(provider.lookup(&stage).await, Ok(Some(_))) {
            let _ = provider.remove_file(&stage).await;
        }
        return match provider.open_write(&stage, true).await {
            Ok(writer) => Ok(Staged {
                writer,
                stage: Some(stage),
                target: target.to_string(),
                modified: None,
            }),
            Err(error) => {
                let _ = provider.remove_file(&stage).await;
                Err(error.at(&uri))
            }
        };
    }

    for _ in 0..STAGE_ATTEMPTS {
        let stage = stage_path(target);

        if !caps.write_if_absent {
            match provider.lookup(&stage).await {
                Ok(Some(_)) => continue,
                Ok(None) => {}
                Err(error) => return Err(error.at(&uri)),
            }
        }

        match provider.open_write(&stage, true).await {
            Ok(writer) => {
                return Ok(Staged {
                    writer,
                    stage: Some(stage),
                    target: target.to_string(),
                    modified: None,
                })
            }
            Err(error) if error.kind == ErrorKind::Exists => continue,
            Err(error) => {
                let _ = provider.remove_file(&stage).await;
                return Err(error.at(&uri));
            }
        }
    }

    Err(Error::new(
        ErrorKind::RemoteFailed,
        "Unable to reserve a unique remote staging file for the overwrite.",
    )
    .at(uri))
}

impl Staged {
    /// Gives the file the modified time `at` once it's written, as far as
    /// the service can: one it refuses leaves the time the file got.
    pub fn keep_modified(&mut self, at: Option<SystemTime>) {
        self.modified = at;
    }

    /// Writes the next chunk.
    pub async fn write(&mut self, provider: &dyn Provider, bytes: Bytes) -> Result<()> {
        self.writer
            .write(bytes)
            .await
            .map_err(|error| error.at(provider.uri(&self.target)))
    }

    /// Throws the write away and removes the stage file.
    pub async fn abort(mut self, provider: &dyn Provider) {
        self.writer.abort().await;
        self.drop_stage(provider).await;
    }

    /// Closes the file, checks the service stored `expected` bytes, gives it
    /// the time [`Staged::keep_modified`] asked for, and puts a staged file
    /// in place of the old one. `hook` is asked at
    /// [`Point::Close`] and [`Point::Commit`].
    pub async fn finish<H>(
        mut self,
        provider: &dyn Provider,
        expected: u64,
        hook: &mut H,
    ) -> Result<()>
    where
        H: FnMut(Point) -> Result<()>,
    {
        let uri = provider.uri(&self.target);

        if let Err(error) = hook(Point::Close) {
            self.abort(provider).await;
            return Err(error);
        }

        let closed = match self.writer.close().await {
            Ok(length) => length,
            Err(error) => {
                self.writer.abort().await;
                self.drop_stage(provider).await;
                return Err(error.at(&uri));
            }
        };

        if closed != expected {
            self.drop_stage(provider).await;
            return Err(length_error(&uri, expected, closed));
        }

        let written = self.stage.clone().unwrap_or_else(|| self.target.clone());
        let stored = match provider.stat(&written).await {
            Ok(stat) => stat,
            Err(error) => {
                self.drop_stage(provider).await;
                return Err(error.at(&uri));
            }
        };

        if !stored.is_file() || stored.size != expected {
            self.drop_stage(provider).await;
            return Err(length_error(&uri, expected, stored.size));
        }

        // Set once the file is closed, so a write can't stamp over it; a
        // rename keeps it.
        if let Some(at) = self.modified {
            let _ = provider.set_modified(&written, at).await;
        }

        if let Some(stage) = self.stage.clone() {
            if let Err(error) = hook(Point::Commit) {
                self.drop_stage(provider).await;
                return Err(error);
            }

            if let Err(error) = provider.rename(&stage, &self.target).await {
                self.drop_stage(provider).await;
                return Err(error.at(&uri));
            }
        }

        Ok(())
    }

    async fn drop_stage(&mut self, provider: &dyn Provider) {
        if let Some(stage) = &self.stage {
            let _ = provider.remove_file(stage).await;
        }
    }
}

/// A hidden stage file beside `target`, with a random name.
fn stage_path(target: &str) -> String {
    let token = rand::random::<[u8; 16]>()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    beside(target, &format!(".phyle-stage-{token}"))
}

/// The item called `name` in the folder `target` is in.
pub(crate) fn beside(target: &str, name: &str) -> String {
    match target.trim_end_matches('/').rsplit_once('/') {
        Some((parent, _)) if !parent.is_empty() => format!("{parent}/{name}"),
        _ => name.to_string(),
    }
}

/// The error for a file whose stored length isn't what was written.
pub(crate) fn length_error(uri: &str, expected: u64, actual: u64) -> Error {
    Error::new(
        ErrorKind::RemoteFailed,
        format!("Remote write length mismatch: expected {expected} bytes, stored {actual}."),
    )
    .at(uri)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_files_are_hidden_siblings_with_random_names() {
        let stage = stage_path("a/b/file.txt");
        let name = stage
            .strip_prefix("a/b/.phyle-stage-")
            .expect("sibling stage");
        assert_eq!(name.len(), 32);
        assert!(name.chars().all(|c| c.is_ascii_hexdigit()));

        assert!(stage_path("file.txt").starts_with(".phyle-stage-"));
        assert_ne!(stage_path("x"), stage_path("x"));
    }
}
