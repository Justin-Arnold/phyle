//! Custom tools and the editor: a command line the user set, run on local
//! items with `%path%`, `%paths%`, `%name%` and `%parent%` filled in. A
//! custom tool's remote items are downloaded first and synced back.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tauri::AppHandle;

use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::location::Location;
use crate::opened;
use crate::paths;
use crate::remote::{staging, RemoteRef, Remotes};

use super::edit_sync::{EditSync, Target};
use super::tokenize::{self, Unsplittable};

const PLACEHOLDERS: [&str; 4] = ["%path%", "%paths%", "%name%", "%parent%"];

/// Runs the custom tool `command` on `paths`, from `cwd` or the first item's
/// folder. Remote items, and a remote `cwd`, are downloaded to a fresh
/// folder first; the downloaded files are synced back when they change.
pub async fn run(
    app: AppHandle,
    remotes: &Remotes,
    edit_sync: &EditSync,
    command: String,
    paths: Vec<String>,
    cwd: Option<String>,
) -> Result<()> {
    let has_remote = paths.iter().any(|path| Location::is_remote(path))
        || cwd.as_deref().and_then(RemoteRef::parse).is_some();

    if !has_remote {
        return jobs::blocking(move || Runner::Tool.run(&command, &paths, cwd.as_deref())).await;
    }

    // The tool runs after this function returns. Keep the workspace until
    // startup cleanup, even when one of its edit watches ends earlier.
    let workspace = opened::new_folder(opened::Kind::Workspace, None)?;
    let mut local_paths = Vec::with_capacity(paths.len());
    let mut synced = Vec::new();

    for path in paths {
        let Some(remote_path) = RemoteRef::parse(&path) else {
            local_paths.push(path);
            continue;
        };
        let local =
            paths::unique_child(&workspace, &staging::leaf_name(&remote_path, "remote-item"));
        remotes.download(remote_path.clone(), &local, true).await?;

        if local.is_file() {
            opened::private_file(&local)?;
            synced.push(Target {
                copy: local.clone(),
                remote: remote_path,
            });
        }
        local_paths.push(local.to_string_lossy().into_owned());
    }

    let local_cwd = match cwd.as_deref().map(|cwd| (cwd, RemoteRef::parse(cwd))) {
        Some((_, Some(remote_path))) => {
            let local = paths::unique_child(&workspace, &staging::leaf_name(&remote_path, "cwd"));
            remotes.download(remote_path, &local, true).await?;
            Some(local.to_string_lossy().into_owned())
        }
        Some((cwd, None)) => Some(cwd.to_string()),
        None => None,
    };

    jobs::blocking(move || Runner::Tool.run(&command, &local_paths, local_cwd.as_deref())).await?;
    edit_sync.watch(&app, synced);
    Ok(())
}

/// The editor command from settings, trimmed; `None` when it is blank.
pub fn editor_command(command: Option<String>) -> Option<String> {
    command
        .map(|command| command.trim().to_string())
        .filter(|command| !command.is_empty())
}

/// Opens the local file `path` with the editor `command`, run from the
/// file's folder.
pub fn run_editor(command: &str, path: &Path) -> Result<()> {
    let cwd = path
        .parent()
        .map(|parent| parent.to_string_lossy().into_owned());
    Runner::Editor.run(
        command,
        &[path.to_string_lossy().into_owned()],
        cwd.as_deref(),
    )
}

/// What a command line is run as, which its error messages name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Runner {
    Tool,
    Editor,
}

impl Runner {
    /// How a message names the runner: at the start of a sentence, and
    /// within one.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Self::Tool => ("Custom tool", "custom tool"),
            Self::Editor => ("Editor", "editor"),
        }
    }

    fn error(message: String) -> Error {
        Error::new(ErrorKind::Tool, message)
    }

    fn empty(self) -> Error {
        Self::error(format!("{} command is empty.", self.names().0))
    }

    fn unclosed(self, quote: char) -> Error {
        Self::error(format!(
            "{} command has an unclosed {quote} quote.",
            self.names().0
        ))
    }

    fn no_items(self) -> Error {
        Self::error(format!(
            "Choose at least one local item before running a {}.",
            self.names().1
        ))
    }

    fn item_not_local(self, path: &str) -> Error {
        Self::error(format!(
            "{}s can run on local files and folders only.",
            self.names().0
        ))
        .at(path)
    }

    fn folder_not_local(self, cwd: &str) -> Error {
        Self::error(format!(
            "{}s can run from local folders only.",
            self.names().0
        ))
        .at(cwd)
    }

    fn failed_to_start(self, error: std::io::Error) -> Error {
        Self::error(format!("Unable to run {}: {error}", self.names().1))
    }

    /// Splits `command` into words.
    fn split(self, command: &str) -> Result<Vec<String>> {
        tokenize::split(command).map_err(|unsplittable| match unsplittable {
            Unsplittable::Unclosed(quote) => self.unclosed(quote),
            Unsplittable::Empty => self.empty(),
        })
    }

    /// Starts `command` on the local items `paths`, from `cwd` (else the
    /// first item's folder) when that is a folder. Without placeholders the
    /// paths are appended as arguments. Doesn't wait for it to finish.
    fn run(self, command: &str, paths: &[String], cwd: Option<&str>) -> Result<()> {
        let command = command.trim();

        if command.is_empty() {
            return Err(self.empty());
        }

        let local_paths = paths
            .iter()
            .map(|path| self.local(path))
            .collect::<Result<Vec<_>>>()?;
        let Some(first) = local_paths.first() else {
            return Err(self.no_items());
        };
        let folder = self.folder(cwd, first)?;
        let fill = Fill {
            paths: local_paths
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect(),
            name: first
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            parent: folder
                .as_ref()
                .map(|folder| folder.to_string_lossy().into_owned())
                .unwrap_or_default(),
        };
        let first_path = fill.paths[0].clone();
        let words = self.split(command)?;
        let mut filled = fill.apply(&words);

        if !has_placeholders(&words) {
            filled.extend(fill.paths);
        }

        let Some((program, args)) = filled
            .split_first()
            .filter(|(program, _)| !program.trim().is_empty())
        else {
            return Err(self.empty().at(first_path));
        };
        let mut child = Command::new(program);
        child
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        // Let spawn fail if the folder disappeared. Falling back to the app's
        // working directory could resolve a relative argument to another file.
        if let Some(folder) = folder.filter(|folder| !folder.as_os_str().is_empty()) {
            child.current_dir(folder);
        }

        child
            .spawn()
            .map_err(|error| self.failed_to_start(error).at(first_path))?;
        Ok(())
    }

    /// A local item's path, with `~` expanded.
    fn local(self, path: &str) -> Result<PathBuf> {
        if Location::is_archive(path) || Location::is_remote(path) {
            return Err(self.item_not_local(path));
        }

        paths::expand(path)
    }

    /// The folder to run from: `cwd` expanded when it is set,
    /// else the first item's folder.
    fn folder(self, cwd: Option<&str>, first: &Path) -> Result<Option<PathBuf>> {
        let Some(cwd) = cwd.map(paths::input).filter(|cwd| !cwd.is_empty()) else {
            return Ok(first.parent().map(Path::to_path_buf));
        };

        if Location::is_archive(cwd) || Location::is_remote(cwd) {
            return Err(self.folder_not_local(cwd));
        }

        paths::expand(cwd).map(Some)
    }
}

/// What a command's placeholders are filled with.
struct Fill {
    /// Every item's path; `%path%` is the first.
    paths: Vec<String>,
    /// The first item's file name.
    name: String,
    /// The folder the command runs from.
    parent: String,
}

impl Fill {
    /// Fills the placeholders in `words`, in one pass over each word, so a
    /// placeholder inside a filled-in value stays as it is. A word that is
    /// just `%paths%` becomes one word per path; inside a word it is the
    /// paths joined by spaces.
    fn apply(&self, words: &[String]) -> Vec<String> {
        let joined = self.paths.join(" ");
        let first = self.paths.first().map_or("", String::as_str);
        let values = [
            first,
            joined.as_str(),
            self.name.as_str(),
            self.parent.as_str(),
        ];
        let mut filled = Vec::new();

        for word in words {
            if word == "%paths%" {
                filled.extend(self.paths.iter().cloned());
                continue;
            }

            let mut out = String::new();
            let mut rest = word.as_str();
            'scan: while !rest.is_empty() {
                for (placeholder, value) in PLACEHOLDERS.iter().zip(values) {
                    if let Some(after) = rest.strip_prefix(placeholder) {
                        out.push_str(value);
                        rest = after;
                        continue 'scan;
                    }
                }
                let next = rest.chars().next().map_or(1, char::len_utf8);
                out.push_str(&rest[..next]);
                rest = &rest[next..];
            }
            filled.push(out);
        }

        filled
    }
}

/// Whether any word holds a placeholder.
fn has_placeholders(words: &[String]) -> bool {
    words.iter().any(|word| {
        PLACEHOLDERS
            .iter()
            .any(|placeholder| word.contains(placeholder))
    })
}

#[cfg(test)]
mod tests;
