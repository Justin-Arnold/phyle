//! Copying and moving items with a remote on at least one side: between
//! remotes (across), from the local disk to a remote (up), and from a remote
//! to the local disk (down). Local-to-local transfers stay with the copier.
//!
//! The remote side always goes through a [`Provider`]; the local side keeps
//! its own rules in [`local`]. Files move in 256 KiB chunks. A file that
//! replaces another is staged (see [`stage`]).
//!
//! A job's new item is written whole into a stage beside where it goes,
//! named for the job, and renamed into place only once complete, where the
//! service can rename without replacing (SMB, SFTP). A failure or a cancel
//! removes the stage. Elsewhere it's written in place, and what a failed
//! copy wrote is cleaned up when nothing was at the destination before.
//! A download is always staged beside its local destination.
//!
//! These functions don't touch the remote listing cache; their callers
//! forget the paths they changed.

pub mod local;

#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::fs::{self, File};
use std::future::Future;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::Bytes;

use super::stage::{self, beside, Point};
use super::{object, occupied, Provider, Stat};
use crate::copier::Symlinks;
use crate::copier::{unstaged, StagedReplace};
use crate::error::{Error, ErrorKind, Result};
use crate::jobs::TransferControl;
use crate::model::EntryKind;
use crate::remote::{uri_for, RemoteRef};
use local::Download;

/// How much of a file moves at a time.
pub(crate) const CHUNK: u64 = 256 * 1024;

/// Copies `from` to `to`. On one remote a file is copied on the server when
/// it can be. Between remotes, `target` is asked for the destination's
/// provider only once the source is known to be there.
pub async fn copy_across<T, Fut>(
    source: &dyn Provider,
    from: &RemoteRef,
    to: &RemoteRef,
    target: T,
    overwrite: bool,
    ctl: &TransferControl,
) -> Result<()>
where
    T: FnOnce() -> Fut,
    Fut: Future<Output = Result<Arc<dyn Provider>>>,
{
    let stat = source
        .stat(&from.inner)
        .await
        .map_err(|error| error.at(from.uri()))?;

    if from.remote == to.remote {
        if stat.is_dir() {
            check_not_inside(from, to)?;
        }
        let existed = check_target(source, from, to, overwrite).await?;

        if let Some(stage) = remote_stage(source, to, ctl, existed).await {
            let written = copy_on_one_remote(source, from, &stage, &stat, false, false, ctl).await;
            return place_stage(source, &stage, to, ctl, written).await;
        }

        let result = copy_on_one_remote(source, from, to, &stat, existed, overwrite, ctl).await;
        clean_up(source, to, &result, overwrite || existed).await;
        return result;
    }

    let target = target().await?;
    let target = target.as_ref();
    let existed = check_target_for(target, stat.is_dir(), to, overwrite).await?;

    if let Some(stage) = remote_stage(target, to, ctl, existed).await {
        let written = if stat.is_dir() {
            copy_folder_across(source, target, from, &stage, ctl).await
        } else {
            copy_file_across(source, target, from, &from.inner, &stage, false, ctl).await
        };
        return place_stage(target, &stage, to, ctl, written).await;
    }

    let result = if stat.is_dir() {
        copy_folder_across(source, target, from, to, ctl).await
    } else {
        copy_file_across(
            source,
            target,
            from,
            &from.inner,
            to,
            existed && overwrite,
            ctl,
        )
        .await
    };

    clean_up(target, to, &result, overwrite || existed).await;

    result
}

/// Copies `from`, whose stat is `stat`, to `to` on the same remote: a file
/// on the server when it can be. `existed` says a file is at `to`, to be
/// replaced when `overwrite` allows.
async fn copy_on_one_remote(
    source: &dyn Provider,
    from: &RemoteRef,
    to: &RemoteRef,
    stat: &Stat,
    existed: bool,
    overwrite: bool,
    ctl: &TransferControl,
) -> Result<()> {
    if stat.is_dir() {
        return copy_folder_across(source, source, from, to, ctl).await;
    }

    ctl.wait(&from.uri()).await?;
    match copy_here_watched(source, from, to, stat.size, !existed, ctl).await {
        Ok(()) => {
            // A copy on the server can stamp the copy with now.
            if let Some(at) = time_of(stat) {
                let _ = source.set_modified(&to.inner, at).await;
            }
            ctl.entry();
            Ok(())
        }
        Err(error) if error.kind == ErrorKind::Unsupported => {
            copy_file_across(
                source,
                source,
                from,
                &from.inner,
                to,
                existed && overwrite,
                ctl,
            )
            .await
        }
        Err(error) => Err(error),
    }
}

/// How often a copy on the server looks at how far it got.
#[cfg(not(test))]
const SERVER_COPY_TICK: Duration = Duration::from_millis(500);
#[cfg(test)]
const SERVER_COPY_TICK: Duration = Duration::from_millis(10);

/// [`Provider::copy_here`] for the file `from`, `size` bytes, with its
/// progress read from how far `to` has grown. The server copies in one
/// call, so this is all the progress there is.
async fn copy_here_watched(
    source: &dyn Provider,
    from: &RemoteRef,
    to: &RemoteRef,
    size: u64,
    if_absent: bool,
    ctl: &TransferControl,
) -> Result<()> {
    let at = from.uri();
    let copy = source.copy_here(&from.inner, &to.inner, if_absent);
    tokio::pin!(copy);
    let mut done = 0;
    ctl.current(&at, 0, size);

    let copied = loop {
        tokio::select! {
            copied = &mut copy => break copied,
            () = tokio::time::sleep(SERVER_COPY_TICK) => {
                // A cancel drops the copy, which closes its files. A pause
                // stops polling it, so the server stops after its chunk.
                if let Err(error) = ctl.wait(&at).await {
                    break Err(error);
                }
                if let Ok(Some(grown)) = source.lookup(&to.inner).await {
                    let now = grown.size.min(size);
                    if now > done {
                        ctl.bytes(now - done);
                        done = now;
                        ctl.current(&at, done, size);
                    }
                }
            }
        }
    };

    match copied {
        Ok(()) => {
            ctl.bytes(size - done);
            ctl.current(&at, size, size);
            Ok(())
        }
        Err(error) => {
            ctl.take_back(done);
            Err(error)
        }
    }
}

/// The stage a job's new item goes through on `target` on its way to `to`:
/// named for the job, beside `to`, when the job named one, nothing is being
/// replaced, and the service can put it in place without replacing
/// anything. One its earlier run left there is removed.
async fn remote_stage(
    target: &dyn Provider,
    to: &RemoteRef,
    ctl: &TransferControl,
    replacing: bool,
) -> Option<RemoteRef> {
    let name = ctl.stage()?;
    if replacing || !target.caps().rename_if_absent {
        return None;
    }
    let stage = RemoteRef {
        remote: to.remote.clone(),
        inner: beside(&to.inner, name),
    };
    if matches!(target.lookup(&stage.inner).await, Ok(Some(_))) {
        let _ = target.delete(&stage.inner).await;
    }
    Some(stage)
}

/// Puts `stage` at `to` once `written` says it's complete and the job
/// wasn't cancelled meanwhile. Otherwise, or when something appeared at
/// `to`, the stage is removed as far as the service lets it.
async fn place_stage(
    target: &dyn Provider,
    stage: &RemoteRef,
    to: &RemoteRef,
    ctl: &TransferControl,
    written: Result<()>,
) -> Result<()> {
    let placed = match written {
        Ok(()) => match ctl.wait(&to.uri()).await {
            Ok(()) => target
                .rename_if_absent(&stage.inner, &to.inner)
                .await
                .map_err(|error| error.at(to.uri())),
            Err(error) => Err(error),
        },
        Err(error) => Err(error),
    };
    if let Err(error) = placed {
        let _ = target.delete(&stage.inner).await;
        return Err(unstaged_remote(error, stage, to));
    }
    Ok(())
}

/// `error` naming `to` where it named a path in `stage`.
fn unstaged_remote(mut error: Error, stage: &RemoteRef, to: &RemoteRef) -> Error {
    let staged = stage.uri();
    if let Some(rest) = error
        .path
        .as_deref()
        .and_then(|path| path.strip_prefix(&staged))
    {
        if rest.is_empty() || rest.starts_with('/') {
            error.path = Some(format!("{}{rest}", to.uri()));
        }
    }
    error
}

/// Moves `from` to `to`: a rename on one remote, a copy and a delete between
/// two, or on one whose service can't rename between the two places, such
/// as two shares on an SMB server.
pub async fn move_across<T, Fut>(
    source: &dyn Provider,
    from: &RemoteRef,
    to: &RemoteRef,
    target: T,
    overwrite: bool,
    ctl: &TransferControl,
) -> Result<()>
where
    T: FnOnce() -> Fut,
    Fut: Future<Output = Result<Arc<dyn Provider>>>,
{
    if from.remote != to.remote {
        copy_across(source, from, to, target, overwrite, ctl).await?;
        return source.delete(&from.inner).await;
    }

    check_folder_not_inside(source, from, to).await?;
    check_target(source, from, to, overwrite).await?;
    match source.rename(&from.inner, &to.inner).await {
        Err(error) if error.kind == ErrorKind::Unsupported => {
            copy_across(source, from, to, target, overwrite, ctl).await?;
            source.delete(&from.inner).await
        }
        result => result,
    }
}

/// What a transfer of `inner` will move, counted before it starts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counted {
    pub bytes: u64,
    /// Files and folders, the item itself included.
    pub entries: u64,
}

/// Counts what is at `inner`: one stat, then one listing per folder, with
/// the sizes the listings give. A folder that can't be listed counts as
/// itself alone. Waits out a pause and stops at a cancel between folders.
pub async fn count(provider: &dyn Provider, inner: &str, ctl: &TransferControl) -> Result<Counted> {
    let uri = provider.uri(inner);
    ctl.wait(&uri).await?;
    let stat = provider.stat(inner).await.map_err(|error| error.at(&uri))?;
    let mut counted = Counted {
        bytes: if stat.is_dir() { 0 } else { stat.size },
        entries: 1,
    };

    if !stat.is_dir() {
        return Ok(counted);
    }

    let mut pending = vec![object::clean(inner)];
    while let Some(folder) = pending.pop() {
        ctl.wait(&provider.uri(&folder)).await?;
        let listing = match provider.list(&folder).await {
            Ok(listing) => futures::TryStreamExt::try_concat(listing).await,
            Err(error) => Err(error),
        };
        let Ok(entries) = listing else {
            continue;
        };

        for entry in entries {
            counted.entries = counted.entries.saturating_add(1);
            match entry.kind {
                EntryKind::Directory => pending.push(object::join(&folder, &entry.name)),
                _ => counted.bytes = counted.bytes.saturating_add(entry.size.unwrap_or(0)),
            }
        }
    }

    Ok(counted)
}

/// Renames `from` to `to` on one remote, refusing to put a folder inside
/// itself.
pub async fn rename(provider: &dyn Provider, from: &RemoteRef, to: &RemoteRef) -> Result<()> {
    if from.remote != to.remote {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Renaming across remote volumes is not supported. Move the item instead.",
        )
        .at(from.uri()));
    }

    check_folder_not_inside(provider, from, to).await?;
    provider.rename(&from.inner, &to.inner).await
}

/// Uploads the local item `from` to `to` on `target`.
pub async fn copy_up(
    target: &dyn Provider,
    from: &Path,
    to: &RemoteRef,
    overwrite: bool,
    symlinks: Symlinks,
    ctl: &TransferControl,
) -> Result<()> {
    let existed = target
        .lookup(&to.inner)
        .await
        .map_err(|error| error.at(to.uri()))?
        .is_some();

    if existed && !overwrite {
        return Err(occupied(to.uri()));
    }
    if let Some(stage) = remote_stage(target, to, ctl, existed).await {
        // What's in the way is refused before the upload, not after it.
        let source = local::source(from, symlinks)?;
        check_target_for(target, source.is_dir(), to, overwrite).await?;
        let written = upload(target, from, &stage, false, symlinks, ctl).await;
        return place_stage(target, &stage, to, ctl, written).await;
    }

    let result = upload(target, from, to, overwrite, symlinks, ctl).await;

    clean_up(target, to, &result, overwrite || existed).await;

    result
}

/// Uploads `from`, then deletes it.
pub async fn move_up(
    target: &dyn Provider,
    from: &Path,
    to: &RemoteRef,
    overwrite: bool,
    symlinks: Symlinks,
    ctl: &TransferControl,
) -> Result<()> {
    copy_up(target, from, to, overwrite, symlinks, ctl).await?;
    local::delete(from)
}

/// Downloads `from` on `source` to the local path `to`.
pub async fn copy_down(
    source: &dyn Provider,
    from: &RemoteRef,
    to: &Path,
    overwrite: bool,
    ctl: &TransferControl,
) -> Result<()> {
    let stat = source
        .stat(&from.inner)
        .await
        .map_err(|error| error.at(from.uri()))?;
    local::check_target(&stat, to, overwrite)?;

    // Written whole into a stage beside `to`, then put in place: a failure
    // or a cancel removes the stage as it drops.
    let staged = StagedReplace::named(to, ctl.stage(), "download")?;
    let written = if stat.is_dir() {
        copy_folder_down(source, from, staged.path(), ctl).await
    } else {
        copy_file_down(source, from, &from.inner, staged.path(), false, ctl).await
    };
    written.map_err(|error| unstaged(error, staged.path(), to))?;
    ctl.wait(&from.uri()).await?;

    if stat.is_file() && overwrite {
        staged.flush(to)?;
        staged.finish(to)
    } else {
        staged.place_new(to)
    }
}

/// Downloads `from`, then deletes it from the remote.
pub async fn move_down(
    source: &dyn Provider,
    from: &RemoteRef,
    to: &Path,
    overwrite: bool,
    ctl: &TransferControl,
) -> Result<()> {
    copy_down(source, from, to, overwrite, ctl).await?;
    source.delete(&from.inner).await
}

/// Whether `to` is free for `from`: `Ok(false)` when nothing is there, and
/// with `overwrite`, `Ok(true)` when a file is there to replace with a file.
async fn check_target(
    provider: &dyn Provider,
    from: &RemoteRef,
    to: &RemoteRef,
    overwrite: bool,
) -> Result<bool> {
    let Some(existing) = existing(provider, to, overwrite).await? else {
        return Ok(false);
    };

    let source = provider
        .stat(&from.inner)
        .await
        .map_err(|error| error.at(from.uri()))?;

    if source.is_dir() || existing.is_dir() {
        return Err(wrong_type(to));
    }

    Ok(true)
}

/// [`check_target`] for a source whose kind is already known.
async fn check_target_for(
    provider: &dyn Provider,
    source_is_dir: bool,
    to: &RemoteRef,
    overwrite: bool,
) -> Result<bool> {
    let Some(existing) = existing(provider, to, overwrite).await? else {
        return Ok(false);
    };

    if source_is_dir || existing.is_dir() {
        return Err(wrong_type(to));
    }

    Ok(true)
}

/// What's at `to`, refusing anything there when not overwriting.
async fn existing(
    provider: &dyn Provider,
    to: &RemoteRef,
    overwrite: bool,
) -> Result<Option<Stat>> {
    let existing = provider
        .lookup(&to.inner)
        .await
        .map_err(|error| error.at(to.uri()))?;

    if existing.is_some() && !overwrite {
        return Err(occupied(to.uri()));
    }

    Ok(existing)
}

fn wrong_type(to: &RemoteRef) -> Error {
    Error::new(
        ErrorKind::TypeConflict,
        "The existing destination has an incompatible type.",
    )
    .at(to.uri())
}

/// Refuses to put the folder `from` inside itself.
async fn check_folder_not_inside(
    provider: &dyn Provider,
    from: &RemoteRef,
    to: &RemoteRef,
) -> Result<()> {
    let source = provider
        .stat(&from.inner)
        .await
        .map_err(|error| error.at(from.uri()))?;

    if source.is_dir() {
        check_not_inside(from, to)?;
    }

    Ok(())
}

fn check_not_inside(from: &RemoteRef, to: &RemoteRef) -> Result<()> {
    if from.remote != to.remote || !object::is_inside(&to.inner, &from.inner) {
        return Ok(());
    }

    Err(Error::new(
        ErrorKind::InvalidPath,
        "A remote directory cannot be copied or moved into one of its own descendants.",
    )
    .at(to.uri()))
}

/// Removes what a copy written in place left at `to` when it failed, as far
/// as it can. Nothing is removed when the copy could replace what was there
/// (`kept`), or when it failed because something appeared at `to` first:
/// that isn't the copy's to remove.
async fn clean_up(provider: &dyn Provider, to: &RemoteRef, result: &Result<()>, kept: bool) {
    match result {
        Err(error) if !kept && error.kind != ErrorKind::Exists => {
            let _ = provider.delete(&to.inner).await;
        }
        _ => {}
    }
}

async fn copy_folder_across(
    source: &dyn Provider,
    target: &dyn Provider,
    from: &RemoteRef,
    to: &RemoteRef,
    ctl: &TransferControl,
) -> Result<()> {
    target
        .create_folder(&to.inner)
        .await
        .map_err(|error| error.at(to.uri()))?;

    ctl.entry();
    let prefix = object::folder(&from.inner);
    // Listing a big tree takes a while, and a cancel shouldn't wait for it.
    let walked = ctl
        .unless_cancelled(&from.uri(), source.walk(&from.inner))
        .await?;
    for item in walked {
        ctl.wait(&uri_for(&from.remote, &item.inner)).await?;
        let Some(relative) = item.inner.strip_prefix(&prefix) else {
            continue;
        };
        let inner = object::join(&to.inner, relative);

        match item.kind {
            EntryKind::Directory => {
                target
                    .create_folder(&inner)
                    .await
                    .map_err(|error| error.at(to.uri()))?;
                ctl.entry();
            }
            EntryKind::File => {
                let child = RemoteRef {
                    remote: to.remote.clone(),
                    inner,
                };
                copy_file_across(source, target, from, &item.inner, &child, false, ctl).await?;
            }
            _ => return Err(unknown_kind(&from.remote, &item.inner)),
        }
    }

    Ok(())
}

async fn copy_file_across(
    source: &dyn Provider,
    target: &dyn Provider,
    from: &RemoteRef,
    inner: &str,
    to: &RemoteRef,
    replace: bool,
    ctl: &TransferControl,
) -> Result<()> {
    let mut run = FileRun::new(ctl, uri_for(&from.remote, inner));

    loop {
        let result =
            copy_file_across_with(source, target, from, inner, to, replace, &mut run, |_| {
                Ok(())
            })
            .await;

        match result {
            Err(error) if run.again_after(&error) => {
                if !replace {
                    let _ = target.remove_file(&to.inner).await;
                }
            }
            result => return result.inspect(|()| ctl.entry()),
        }
    }
}

/// Copies the file `inner` (part of `from`) to `to` in chunks, waiting on
/// `run` and asking `hook` before each write, and `hook` again before close
/// and before commit.
#[allow(clippy::too_many_arguments)]
async fn copy_file_across_with<H>(
    source: &dyn Provider,
    target: &dyn Provider,
    from: &RemoteRef,
    inner: &str,
    to: &RemoteRef,
    replace: bool,
    run: &mut FileRun<'_>,
    mut hook: H,
) -> Result<()>
where
    H: FnMut(Point) -> Result<()>,
{
    let stat = source
        .stat(inner)
        .await
        .map_err(|error| error.at(from.uri()))?;
    let reader = source
        .open_read(inner)
        .await
        .map_err(|error| error.at(from.uri()))?;
    let mut staged = stage::open(target, &to.inner, replace, run.ctl.stage()).await?;
    staged.keep_modified(time_of(&stat));
    let mut offset = 0;
    run.start(stat.size);

    while offset < stat.size {
        if let Err(error) = run.before_chunk().await {
            staged.abort(target).await;
            return Err(error);
        }

        let end = offset.saturating_add(CHUNK).min(stat.size);
        let bytes = match reader.read(offset..end).await {
            Ok(bytes) => bytes,
            Err(error) => {
                staged.abort(target).await;
                return Err(error.at(from.uri()));
            }
        };

        if let Err(error) = check_length(&from.remote, inner, end - offset, bytes.len() as u64) {
            staged.abort(target).await;
            return Err(error);
        }

        if let Err(error) = hook(Point::Write) {
            staged.abort(target).await;
            return Err(error);
        }

        if let Err(error) = staged.write(target, bytes).await {
            staged.abort(target).await;
            return Err(error);
        }

        run.wrote(end - offset);
        offset = end;
    }

    staged.finish(target, stat.size, &mut hook).await
}

/// Uploads after the destination was looked at: a folder, or a file.
async fn upload(
    target: &dyn Provider,
    from: &Path,
    to: &RemoteRef,
    overwrite: bool,
    symlinks: Symlinks,
    ctl: &TransferControl,
) -> Result<()> {
    let source = local::source(from, symlinks)?;
    let existed = check_target_for(target, source.is_dir(), to, overwrite).await?;

    if source.is_dir() {
        copy_folder_up(target, from, to, overwrite, symlinks, ctl).await
    } else {
        copy_file_up(target, from, to, existed && overwrite, ctl).await
    }
}

async fn copy_folder_up(
    target: &dyn Provider,
    from: &Path,
    to: &RemoteRef,
    overwrite: bool,
    symlinks: Symlinks,
    ctl: &TransferControl,
) -> Result<()> {
    let mut visited = HashSet::new();
    local::visit(from, &mut visited)?;

    target
        .create_folder(&to.inner)
        .await
        .map_err(|error| error.at(to.uri()))?;

    ctl.entry();
    let mut pending = vec![(from.to_path_buf(), object::clean(&to.inner))];

    while let Some((folder, inner)) = pending.pop() {
        for child in fs::read_dir(&folder)
            .map_err(|error| Error::io("Unable to read source directory", &folder, error))?
        {
            let child = child.map_err(|error| {
                Error::io("Unable to read source directory entry", &folder, error)
            })?;
            let child_path = child.path();
            ctl.wait(&child_path.to_string_lossy()).await?;
            let child_ref = RemoteRef {
                remote: to.remote.clone(),
                inner: object::child(&inner, &child.file_name())?,
            };
            let child_source = local::source(&child_path, symlinks)?;

            check_target_for(target, child_source.is_dir(), &child_ref, overwrite).await?;

            if child_source.is_dir() {
                local::visit(&child_path, &mut visited)?;
                target.create_folder(&child_ref.inner).await?;
                ctl.entry();
                pending.push((child_path, child_ref.inner));
            } else {
                copy_file_up(target, &child_path, &child_ref, false, ctl).await?;
            }
        }
    }

    Ok(())
}

async fn copy_file_up(
    target: &dyn Provider,
    from: &Path,
    to: &RemoteRef,
    replace: bool,
    ctl: &TransferControl,
) -> Result<()> {
    let mut run = FileRun::new(ctl, from.to_string_lossy().into_owned());

    loop {
        match copy_file_up_with(target, from, to, replace, &mut run, |_| Ok(())).await {
            Err(error) if run.again_after(&error) => {
                if !replace {
                    let _ = target.remove_file(&to.inner).await;
                }
            }
            result => return result.inspect(|()| ctl.entry()),
        }
    }
}

/// Uploads the local file `from` to `to` in chunks, waiting on `run` and
/// asking `hook` before each write, and `hook` again before close and before
/// commit.
async fn copy_file_up_with<H>(
    target: &dyn Provider,
    from: &Path,
    to: &RemoteRef,
    replace: bool,
    run: &mut FileRun<'_>,
    mut hook: H,
) -> Result<()>
where
    H: FnMut(Point) -> Result<()>,
{
    let metadata = fs::metadata(from)
        .map_err(|error| Error::io("Unable to read source metadata", from, error))?;
    let expected = metadata.len();
    let mut file =
        File::open(from).map_err(|error| Error::io("Unable to open source file", from, error))?;
    let mut staged = stage::open(target, &to.inner, replace, run.ctl.stage()).await?;
    staged.keep_modified(metadata.modified().ok());
    let mut written = 0_u64;
    run.start(expected);

    loop {
        if let Err(error) = run.before_chunk().await {
            staged.abort(target).await;
            return Err(error);
        }

        let bytes = match read_chunk(file).await {
            Ok((returned, bytes)) => {
                file = returned;
                bytes
            }
            Err(error) => {
                staged.abort(target).await;
                return Err(Error::io("Unable to read source file", from, error));
            }
        };

        if bytes.is_empty() {
            break;
        }

        if let Err(error) = hook(Point::Write) {
            staged.abort(target).await;
            return Err(error);
        }

        let length = bytes.len() as u64;
        if let Err(error) = staged.write(target, bytes).await {
            staged.abort(target).await;
            return Err(error);
        }

        run.wrote(length);
        written = written.saturating_add(length);
    }

    if written != expected {
        staged.abort(target).await;
        return Err(stage::length_error(&to.uri(), expected, written));
    }

    staged.finish(target, expected, &mut hook).await
}

/// Reads up to one chunk of `file` on the blocking pool, handing the file
/// back with what was read.
async fn read_chunk(mut file: File) -> std::io::Result<(File, Bytes)> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut buffer = vec![0_u8; CHUNK as usize];
        let length = file.read(&mut buffer)?;
        buffer.truncate(length);
        Ok((file, Bytes::from(buffer)))
    })
    .await
    .map_err(std::io::Error::other)?
}

async fn copy_folder_down(
    source: &dyn Provider,
    from: &RemoteRef,
    to: &Path,
    ctl: &TransferControl,
) -> Result<()> {
    fs::create_dir_all(to)
        .map_err(|error| Error::io("Unable to create destination directory", to, error))?;
    ctl.entry();

    let prefix = object::folder(&from.inner);
    // Listing a big tree takes a while, and a cancel shouldn't wait for it.
    let walked = ctl
        .unless_cancelled(&from.uri(), source.walk(&from.inner))
        .await?;
    for item in walked {
        ctl.wait(&uri_for(&from.remote, &item.inner)).await?;
        let Some(relative) = item.inner.strip_prefix(&prefix) else {
            continue;
        };
        let target = to.join(relative);

        match item.kind {
            EntryKind::Directory => {
                fs::create_dir_all(&target).map_err(|error| {
                    Error::io("Unable to create destination directory", &target, error)
                })?;
                ctl.entry();
            }
            EntryKind::File => {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).map_err(|error| {
                        Error::io("Unable to create destination directory", parent, error)
                    })?;
                }
                copy_file_down(source, from, &item.inner, &target, false, ctl).await?;
            }
            _ => return Err(unknown_kind(&from.remote, &item.inner)),
        }
    }

    Ok(())
}

/// Selection tools may never turn a selected file into a recursive transfer.
pub(crate) async fn require_file(source: &dyn Provider, from: &RemoteRef) -> Result<()> {
    if !source.stat(&from.inner).await?.is_file() {
        return Err(Error::new(ErrorKind::Tool, "Choose individual remote files.").at(from.uri()));
    }
    Ok(())
}

/// Keep the file-only operation even if the server changes after preflight.
pub(crate) async fn download_file(
    source: &dyn Provider,
    from: &RemoteRef,
    to: &Path,
) -> Result<()> {
    copy_file_down(
        source,
        from,
        &from.inner,
        to,
        false,
        &TransferControl::default(),
    )
    .await
}

async fn copy_file_down(
    source: &dyn Provider,
    from: &RemoteRef,
    inner: &str,
    to: &Path,
    overwrite: bool,
    ctl: &TransferControl,
) -> Result<()> {
    let mut run = FileRun::new(ctl, uri_for(&from.remote, inner));

    loop {
        match copy_file_down_with(source, from, inner, to, overwrite, &mut run, || Ok(())).await {
            Err(error) if run.again_after(&error) => {
                if !overwrite {
                    local::clean_up(to);
                }
            }
            result => return result.inspect(|()| ctl.entry()),
        }
    }
}

/// The modified time `stat` gives, as a time.
fn time_of(stat: &Stat) -> Option<SystemTime> {
    stat.modified_at
        .map(|seconds| UNIX_EPOCH + Duration::from_secs(seconds))
}

/// One chunk for the writing side of a download, or the word to finish.
enum Chunk {
    Bytes(Bytes),
    Done,
}

/// Downloads the file `inner` (part of `from`) to `to` in chunks, waiting
/// on `run` and asking `before_read` before each one. The local file is
/// written by one task on the blocking pool, two chunks behind the reads at
/// most, so the disk and the network work at the same time.
async fn copy_file_down_with<H>(
    source: &dyn Provider,
    from: &RemoteRef,
    inner: &str,
    to: &Path,
    overwrite: bool,
    run: &mut FileRun<'_>,
    mut before_read: H,
) -> Result<()>
where
    H: FnMut() -> Result<()>,
{
    let stat = source
        .stat(inner)
        .await
        .map_err(|error| error.at(from.uri()))?;
    let reader = source
        .open_read(inner)
        .await
        .map_err(|error| error.at(from.uri()))?;
    let destination = to.to_path_buf();
    let mut download = on_blocking_pool(to, move || Download::new(&destination, overwrite)).await?;
    download.keep_modified(time_of(&stat));

    let (sender, mut receiver) = tokio::sync::mpsc::channel::<Chunk>(2);
    let writer = tauri::async_runtime::spawn_blocking(move || -> Result<()> {
        while let Some(chunk) = receiver.blocking_recv() {
            match chunk {
                Chunk::Bytes(bytes) => download.write_all(&bytes)?,
                Chunk::Done => return download.finish(),
            }
        }
        // The reads stopped early; dropping the download removes its stage.
        Ok(())
    });

    run.start(stat.size);
    let read = async {
        let mut offset = 0;
        while offset < stat.size {
            run.before_chunk().await?;
            before_read()?;
            let end = offset.saturating_add(CHUNK).min(stat.size);
            let bytes = reader
                .read(offset..end)
                .await
                .map_err(|error| error.at(from.uri()))?;
            check_length(&from.remote, inner, end - offset, bytes.len() as u64)?;

            if sender.send(Chunk::Bytes(bytes)).await.is_err() {
                // The writer stopped; its error says why.
                return Ok(false);
            }
            run.wrote(end - offset);
            offset = end;
        }
        Ok(sender.send(Chunk::Done).await.is_ok())
    }
    .await;
    drop(sender);

    let written = writer.await.map_err(|error| {
        Error::new(
            ErrorKind::TaskJoin,
            format!("Writing the download failed: {error}"),
        )
        .at(to.to_string_lossy().into_owned())
    })?;

    read?;
    written
}

/// One file's copy under a transfer's control: its progress, and whether
/// it waited out a pause, so a write a long pause broke (a server letting
/// the stream time out) starts the file again, once.
struct FileRun<'a> {
    ctl: &'a TransferControl,
    at: String,
    size: u64,
    done: u64,
    paused: bool,
    retried: bool,
}

impl<'a> FileRun<'a> {
    fn new(ctl: &'a TransferControl, at: String) -> Self {
        Self {
            ctl,
            at,
            size: 0,
            done: 0,
            paused: false,
            retried: false,
        }
    }

    /// The copy of a file of `size` bytes begins.
    fn start(&mut self, size: u64) {
        self.size = size;
        self.done = 0;
        self.ctl.current(&self.at, 0, size);
    }

    /// Waits out a pause, then fails if the job was cancelled.
    async fn before_chunk(&mut self) -> Result<()> {
        if self.ctl.is_pausing() {
            self.paused = true;
        }
        self.ctl.wait(&self.at).await
    }

    /// `bytes` more of the file moved.
    fn wrote(&mut self, bytes: u64) {
        self.done = self.done.saturating_add(bytes);
        self.ctl.current(&self.at, self.done, self.size);
        self.ctl.bytes(bytes);
    }

    /// Whether to copy the file again after `error`: only once, and only
    /// when it waited out a pause and wasn't cancelled. Saying yes takes
    /// back the bytes it counted.
    fn again_after(&mut self, error: &Error) -> bool {
        let again = self.paused && !self.retried && error.kind != ErrorKind::Cancelled;

        if again {
            self.ctl.take_back(self.done);
            self.done = 0;
            self.paused = false;
            self.retried = true;
        }

        again
    }
}

async fn on_blocking_pool<T, F>(path: &Path, task: F) -> Result<T>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T> + Send + 'static,
{
    let path: PathBuf = path.to_path_buf();
    tauri::async_runtime::spawn_blocking(task)
        .await
        .map_err(|error| {
            Error::new(ErrorKind::TaskJoin, format!("File task failed: {error}"))
                .at(path.to_string_lossy().into_owned())
        })?
}

/// Refuses a chunk shorter than the range asked for.
pub(crate) fn check_length(remote: &str, inner: &str, expected: u64, received: u64) -> Result<()> {
    if received == expected {
        return Ok(());
    }

    Err(Error::new(
        ErrorKind::RemoteFailed,
        format!("Remote file ended unexpectedly: expected {expected} bytes, received {received}."),
    )
    .at(uri_for(remote, inner)))
}

fn unknown_kind(remote: &str, inner: &str) -> Error {
    Error::new(
        ErrorKind::RemoteFailed,
        "The remote item type could not be determined, so the directory copy was stopped before it could be reported as complete.",
    )
    .at(uri_for(remote, inner))
}
