//! Git status of a local file or folder, from the `git` command.

use std::path::Path;
use std::process::Command;

use serde::Serialize;

use crate::error::Result;
use crate::jobs;
use crate::location::Location;
use crate::paths;

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    /// The repository's top folder.
    pub root: String,
    /// Its name.
    pub repository: String,
    pub branch: Option<String>,
    pub commit: Option<String>,
    /// The status in words, such as "Modified" or "Contains 3 changes".
    pub status: String,
    /// The first change's two-letter porcelain code.
    pub status_code: Option<String>,
    pub changed_entries: usize,
}

/// The git repository, branch, commit and status of a local path, or `None`
/// outside a repository, in an archive or on a remote.
pub async fn info(path: String) -> Result<Option<GitStatus>> {
    if Location::is_archive(&path) || Location::is_remote(&path) {
        return Ok(None);
    }

    let at = path.clone();
    jobs::blocking_as("Git metadata lookup failed", Some(at), move || {
        status_of(&path)
    })
    .await
}

fn status_of(path: &str) -> Result<Option<GitStatus>> {
    let path = paths::expand(path)?;
    let is_folder = std::fs::metadata(&path).is_ok_and(|metadata| metadata.is_dir());
    let git = Git {
        dir: if is_folder {
            &path
        } else {
            path.parent().unwrap_or_else(|| Path::new("."))
        },
    };

    let Some(root) = git.run(&["rev-parse", "--show-toplevel"]) else {
        return Ok(None);
    };
    let pathspec = pathspec(&path, is_folder);
    let branch = git.branch();
    let commit = git.run(&["rev-parse", "--short", "HEAD"]);
    let porcelain = git
        .run(&["status", "--porcelain=v1", "-uno", "--", &pathspec])
        .unwrap_or_default();
    let mut changes = porcelain.lines().collect::<Vec<_>>();

    if changes.is_empty()
        && !is_folder
        && git
            .run(&[
                "ls-files",
                "--others",
                "--exclude-standard",
                "--",
                &pathspec,
            ])
            .is_some_and(|untracked| !untracked.trim().is_empty())
    {
        changes.push("??");
    }

    let repository = Path::new(&root)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| root.clone());

    Ok(Some(GitStatus {
        repository,
        branch,
        commit,
        status: describe(&changes),
        status_code: changes.first().map(|line| code_of(line)),
        changed_entries: changes.len(),
        root,
    }))
}

/// `git`, run in one folder.
struct Git<'a> {
    dir: &'a Path,
}

impl Git<'_> {
    /// What git printed, trimmed, when it succeeded and printed something.
    fn run(&self, args: &[&str]) -> Option<String> {
        let output = Command::new("git")
            .args(args)
            .current_dir(self.dir)
            .output()
            .ok()?;

        if !output.status.success() {
            return None;
        }

        let printed = String::from_utf8_lossy(&output.stdout).trim().to_string();
        (!printed.is_empty()).then_some(printed)
    }

    /// The branch checked out, or "Detached <commit>".
    fn branch(&self) -> Option<String> {
        self.run(&["branch", "--show-current"]).or_else(|| {
            self.run(&["rev-parse", "--short", "HEAD"])
                .map(|commit| format!("Detached {commit}"))
        })
    }
}

/// What to ask git about, relative to the folder it runs in: a file by its
/// name, a folder as `.`.
fn pathspec(path: &Path, is_folder: bool) -> String {
    if is_folder {
        return ".".to_string();
    }

    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| ".".to_string())
}

/// A porcelain line's two-letter status code.
fn code_of(line: &str) -> String {
    line.chars().take(2).collect()
}

/// Porcelain status lines in words: one change by its kind, several by
/// their count.
fn describe(changes: &[&str]) -> String {
    let [change] = changes else {
        return match changes.len() {
            0 => "Clean".to_string(),
            count => format!("Contains {count} changes"),
        };
    };
    let code = code_of(change);

    match code.as_str() {
        "??" => return "Untracked".to_string(),
        "!!" => return "Ignored".to_string(),
        code if code.contains('U') => return "Conflict".to_string(),
        _ => {}
    }

    let mut labels = Vec::new();

    for marker in code.chars() {
        let label = match marker {
            'M' => "Modified",
            'A' => "Added",
            'D' => "Deleted",
            'R' => "Renamed",
            'C' => "Copied",
            'T' => "Type changed",
            _ => continue,
        };

        if !labels.contains(&label) {
            labels.push(label);
        }
    }

    if labels.is_empty() {
        "Changed".to_string()
    } else {
        labels.join(", ")
    }
}

#[cfg(test)]
mod tests;
