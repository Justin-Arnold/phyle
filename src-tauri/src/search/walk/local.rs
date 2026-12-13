//! The local walker: a walk of a folder on disk that honours ignore files,
//! each entry matched by name and each file by content.

use std::fs::{self, Metadata};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf, MAIN_SEPARATOR};
use std::time::UNIX_EPOCH;

use ignore::WalkBuilder;

use crate::error::{Error, ErrorKind, Result};
use crate::jobs::JobCtx;
use crate::location::Location;
use crate::paths;
use crate::search::category::Kind;
use crate::search::index::{scan_key, NameIndex};
use crate::search::text::{best_in_file, BestLine, LineHit};
use crate::search::unified::{Plan, SearchResults, Sweep};

use super::{Candidate, Reach};

/// A local search root: `~` expanded, archive and remote paths refused.
pub(crate) fn local_root(root: &str) -> Result<PathBuf> {
    let trimmed = root.trim();

    if trimmed.is_empty() || trimmed == "~" || trimmed.starts_with("~/") {
        return paths::expand(trimmed);
    }

    if Location::is_archive(trimmed) || Location::is_remote(trimmed) {
        return Err(Error::new(
            ErrorKind::Unsupported,
            "Fuzzy file search currently supports local folders only.",
        )
        .at(trimmed.to_string()));
    }

    Ok(PathBuf::from(trimmed))
}

/// Searches the local folder `root` as `plan` says.
pub(crate) fn search_local(
    job: &JobCtx,
    index: &NameIndex,
    root: &str,
    plan: &Plan,
) -> Result<SearchResults> {
    let root_path = local_root(root)?;
    let metadata = fs::metadata(&root_path)
        .map_err(|error| Error::io("Unable to read search root", &root_path, error))?;

    if !metadata.is_dir() {
        return Err(
            Error::new(ErrorKind::NotAFolder, "Search root must be a local folder.")
                .at(root_path.to_string_lossy().into_owned()),
        );
    }

    let key = scan_key("local", &root_path.to_string_lossy(), &plan.reach);
    let mut sweep = match Sweep::open(job, root, plan, index, key)? {
        ControlFlow::Break(results) => return Ok(results),
        ControlFlow::Continue(sweep) => sweep,
    };

    for entry in walker(&root_path, plan.reach).build() {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        job.checkpoint(Some(path))?;

        if path == root_path {
            continue;
        }

        let Some((candidate, metadata)) = Candidate::local(&root_path, path, plan.reach) else {
            continue;
        };

        if let Some(category) = sweep.admit(&candidate) {
            let line = file_content(job, path, &metadata, &candidate, plan)?;
            sweep.settle(&candidate, category, line);
        }

        sweep.tick();
    }

    Ok(sweep.finish())
}

/// The walk of `root`, the root itself first, which `search_local` skips.
/// The root stays in the walk because the `ignore` crate reads a folder's
/// ignore files when it enters it: hiding the root with `min_depth(1)` left
/// the root's own `.ignore` and `.gitignore` unread, and with ignore files
/// turned off it made the crate panic on any root that has entries.
fn walker(root: &Path, reach: Reach) -> WalkBuilder {
    let mut builder = WalkBuilder::new(root);
    builder
        .hidden(!reach.hidden)
        .follow_links(reach.follow_links);

    if let Some(max_depth) = reach.max_depth {
        builder.max_depth(Some(max_depth.max(1)));
    }

    if !reach.ignore_files {
        builder
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false);
    }

    builder
}

/// The best matching line of the file at `path`, when content is searched
/// and the file is small enough. A file that can't be read has none.
fn file_content(
    job: &JobCtx,
    path: &Path,
    metadata: &Metadata,
    candidate: &Candidate,
    plan: &Plan,
) -> Result<Option<LineHit>> {
    let Some(needle) = &plan.needle else {
        return Ok(None);
    };

    if !metadata.is_file() || metadata.len() > plan.max_content_bytes {
        return Ok(None);
    }

    let lines = BestLine::new(&candidate.name, &candidate.parent, needle);

    let mut checkpoint = || job.checkpoint(Some(path));

    match best_in_file(path, lines, plan.max_content_bytes, &mut checkpoint) {
        Ok(line) => Ok(line),
        Err(error) if error.kind == ErrorKind::Cancelled => Err(error),
        Err(_) => Ok(None),
    }
}

impl Candidate {
    /// The candidate for `path` under `root`, with the metadata it was
    /// judged by: a followed symlink's target's, otherwise the entry's own.
    /// `None` when the entry is gone.
    fn local(root: &Path, path: &Path, reach: Reach) -> Option<(Self, Metadata)> {
        let own = fs::symlink_metadata(path).ok()?;
        let is_symlink = own.file_type().is_symlink();
        let metadata = if is_symlink && reach.follow_links {
            fs::metadata(path).unwrap_or(own)
        } else {
            own
        };
        let kind = Kind::local(&metadata, is_symlink, reach.follow_links);
        let candidate = Self {
            name: path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            path: path.to_string_lossy().into_owned(),
            parent: path.parent().unwrap_or(root).to_string_lossy().into_owned(),
            kind,
            relative: path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace(MAIN_SEPARATOR, "/"),
            size: metadata.is_file().then_some(metadata.len()),
            modified: metadata
                .modified()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|age| age.as_secs()),
        };

        Some((candidate, metadata))
    }
}
