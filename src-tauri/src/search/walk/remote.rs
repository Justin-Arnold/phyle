//! The remote walker: a depth-first listing of a remote folder, each entry
//! matched by name and each file by content read from the remote. A
//! symlinked folder is walked into, and a symlinked file read, only when
//! links are followed.

use std::ops::ControlFlow;
use std::path::Path;

use crate::error::{ErrorKind, Result};
use crate::jobs::JobCtx;
use crate::model::{Entry, EntryKind};
use crate::provider::{self, At, Role};
use crate::remote::{self, RemoteRef, Remotes};
use crate::search::category::Kind;
use crate::search::extract::searchable_text;
use crate::search::index::{scan_key, NameIndex};
use crate::search::text::{BestLine, LineHit};
use crate::search::unified::{Plan, SearchResults, Sweep};

use super::Candidate;

/// How many links deep a walk goes on a remote that can't say where a link
/// leads, so a link back up the tree can't keep it going.
const MAX_LINKS: usize = 16;

/// The folders a walk has been through, by where they really are, so a
/// followed link to one of them isn't walked again.
struct Walked {
    /// The real paths of the folder searched and of each followed link.
    roots: Vec<String>,
}

impl Walked {
    /// Whether the folder `real` is, or lies inside, one already walked;
    /// noted when it isn't.
    fn seen(&mut self, real: String) -> bool {
        let inside = |root: &String| {
            real == *root
                || real
                    .strip_prefix(root.as_str())
                    .is_some_and(|rest| rest.starts_with('/') || root.ends_with('/'))
        };
        if self.roots.iter().any(inside) {
            return true;
        }
        self.roots.push(real);
        false
    }
}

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
    let sweep = match Sweep::open(job, root, plan, index, key)? {
        ControlFlow::Break(results) => return Ok(results),
        ControlFlow::Continue(sweep) => sweep,
    };
    let start = provider::open_remote(remotes, start, Role::Transfer).await?;
    walk(job, sweep, root, &start, plan).await
}

/// Searches the remote folder `start` without a cached scan, for tests that
/// open the remote themselves.
#[cfg(test)]
pub(crate) async fn search_at(
    job: &JobCtx,
    root: &str,
    start: &At<'_>,
    plan: &Plan,
) -> Result<SearchResults> {
    let index = NameIndex::default();
    let key = scan_key("remote", root, &plan.reach);
    match Sweep::open(job, root, plan, &index, key)? {
        ControlFlow::Break(results) => Ok(results),
        ControlFlow::Continue(sweep) => walk(job, sweep, root, start, plan).await,
    }
}

/// Walks the opened remote folder `start` into `sweep`.
async fn walk(
    job: &JobCtx,
    mut sweep: Sweep<'_>,
    root: &str,
    start: &At<'_>,
    plan: &Plan,
) -> Result<SearchResults> {
    let follow = plan.reach.follow_links;
    let mut walked = match start.provider().real_path(start.inner()).await {
        Ok(Some(real)) if follow => Some(Walked { roots: vec![real] }),
        _ => None,
    };
    // Each folder with how deep it is and how many links led to it.
    let mut folders = vec![(start.inner().to_string(), 0_usize, 0_usize)];

    while let Some((folder, depth, links)) = folders.pop() {
        job.wait(None).await?;

        for entry in start.at(folder).list().await? {
            job.wait(None).await?;

            if entry.is_hidden && !plan.reach.hidden {
                continue;
            }

            let is_link = entry.is_symlink || entry.kind == EntryKind::Symlink;
            if entry.kind == EntryKind::Directory
                && (!is_link || follow)
                && descends(depth, plan.reach.max_depth)
            {
                if let Some(child) = RemoteRef::parse(&entry.path) {
                    let links = links + usize::from(is_link);
                    let again = is_link
                        && match walked.as_mut() {
                            Some(walked) => match start.provider().real_path(&child.inner).await {
                                Ok(Some(real)) => walked.seen(real),
                                _ => true,
                            },
                            None => links > MAX_LINKS,
                        };
                    if !again {
                        folders.push((child.inner, depth + 1, links));
                    }
                }
            }

            let candidate = Candidate::remote(root, &entry, follow);

            if let Some(category) = sweep.admit(&candidate) {
                let line = file_content(job, start, &entry, &candidate, plan).await?;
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
    let is_link = entry.is_symlink || entry.kind == EntryKind::Symlink;
    let readable = if is_link {
        plan.reach.follow_links && entry.kind != EntryKind::Directory
    } else {
        entry.kind == EntryKind::File
    };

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
    /// The candidate for a remote `entry` found below `root`. A link that
    /// isn't followed is a link, as it is in a local search.
    fn remote(root: &str, entry: &Entry, follow: bool) -> Self {
        Self {
            name: entry.name.clone(),
            path: entry.path.clone(),
            parent: parent_uri(&entry.path),
            kind: if entry.is_symlink && !follow {
                Kind::Symlink
            } else {
                entry.kind.into()
            },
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
