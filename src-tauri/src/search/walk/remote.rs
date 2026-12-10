//! The remote walker: a depth-first listing of a remote folder, each entry
//! matched by name and each file by content read from the remote.

use std::ops::ControlFlow;
use std::path::Path;

use crate::error::{ErrorKind, Result};
use crate::jobs::JobCtx;
use crate::model::{Entry, EntryKind};
use crate::provider::{self, At, Role};
use crate::remote::{self, RemoteRef, Remotes};
use crate::search::extract::searchable_text;
use crate::search::index::{scan_key, NameIndex};
use crate::search::text::{BestLine, LineHit};
use crate::search::unified::{Plan, SearchResults, Sweep};

use super::Candidate;

/// Searches the remote folder `start`, written `root`, as `plan` says.
pub(crate) async fn search_remote(
    job: &JobCtx,
    remotes: &Remotes,
    index: &NameIndex,
    root: &str,
    start: RemoteRef,
    plan: &Plan,
) -> Result<SearchResults> {
    let key = scan_key("remote", root, &plan.reach);
    let mut sweep = match Sweep::open(job, root, plan, index, key)? {
        ControlFlow::Break(results) => return Ok(results),
        ControlFlow::Continue(sweep) => sweep,
    };
    let start = provider::open_remote(remotes, start, Role::Transfer).await?;
    let mut folders = vec![(start.inner().to_string(), 0_usize)];

    while let Some((folder, depth)) = folders.pop() {
        job.wait(None).await?;

        for entry in start.at(folder).list().await? {
            job.wait(None).await?;

            if entry.is_hidden && !plan.reach.hidden {
                continue;
            }

            if entry.kind == EntryKind::Directory && descends(depth, plan.reach.max_depth) {
                if let Some(child) = RemoteRef::parse(&entry.path) {
                    folders.push((child.inner, depth + 1));
                }
            }

            let candidate = Candidate::remote(root, &entry);

            if let Some(category) = sweep.admit(&candidate) {
                let line = file_content(job, &start, &entry, &candidate, plan).await?;
                sweep.settle(&candidate, category, line);
            }

            sweep.tick();
        }
    }

    Ok(sweep.finish())
}

/// Whether the folders inside a folder at `depth` are walked too.
fn descends(depth: usize, max_depth: Option<usize>) -> bool {
    max_depth.is_none_or(|max_depth| depth + 1 < max_depth.max(1))
}

/// The best matching line of the remote file `entry`, when content is
/// searched and the file is small enough. A file that can't be read has none.
async fn file_content(
    job: &JobCtx,
    start: &At<'_>,
    entry: &Entry,
    candidate: &Candidate,
    plan: &Plan,
) -> Result<Option<LineHit>> {
    let Some(needle) = &plan.needle else {
        return Ok(None);
    };
    let readable = entry.kind == EntryKind::File
        || (entry.kind == EntryKind::Symlink && plan.reach.follow_links);

    if !readable || entry.size.is_some_and(|size| size > plan.max_content_bytes) {
        return Ok(None);
    }

    let Some(path) = RemoteRef::parse(&entry.path) else {
        return Ok(None);
    };
    let head = match start
        .at(path.inner)
        .read_whole(plan.max_content_bytes, || job.check(None))
        .await
    {
        Ok(head) if !head.truncated => head,
        Err(error) if error.kind == ErrorKind::Cancelled => return Err(error),
        _ => return Ok(None),
    };

    job.wait(None).await?;
    let Some(text) = searchable_text(Path::new(&entry.name), &head.bytes) else {
        return Ok(None);
    };
    job.wait(None).await?;

    // The scan runs on this runtime worker, so it only checks for a cancel.
    BestLine::new(&candidate.name, &candidate.parent, needle).scan(&text, || job.check(None))
}

impl Candidate {
    /// The candidate for a remote `entry` found below `root`.
    fn remote(root: &str, entry: &Entry) -> Self {
        Self {
            name: entry.name.clone(),
            path: entry.path.clone(),
            parent: parent_uri(&entry.path),
            kind: entry.kind.into(),
            relative: entry
                .path
                .strip_prefix(root)
                .unwrap_or(&entry.path)
                .trim_start_matches('/')
                .to_string(),
            size: entry.size,
            modified: entry.modified_at,
        }
    }
}

/// The URI of the folder holding the remote item `uri`, or an empty string
/// when `uri` is not a remote URI.
fn parent_uri(uri: &str) -> String {
    let Some(item) = RemoteRef::parse(uri) else {
        return String::new();
    };
    let path = item.inner.trim_matches('/');
    let folder = path.rfind('/').map_or("", |slash| &path[..slash]);

    remote::uri_for(&item.remote, folder)
}
