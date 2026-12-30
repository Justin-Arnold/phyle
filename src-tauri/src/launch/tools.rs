//! Custom tools and the editor: a command line the user set, run on local
//! items with `%path%`, `%paths%`, `%name%` and `%parent%` filled in. A
//! custom tool's remote items are downloaded first and synced back.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tauri::{AppHandle, Manager};

use crate::error::{Error, ErrorKind, Result};
use crate::jobs;
use crate::location::Location;
use crate::opened;
use crate::paths;
use crate::provider::{transfer, Role};
use crate::remote::{staging, RemoteRef, Remotes};

use super::edit_sync::{EditSync, Target};
use super::tokenize::{self, Unsplittable};

const PLACEHOLDERS: [&str; 4] = ["%path%", "%paths%", "%name%", "%parent%"];

/// Only the requested regular files enter the workspace. In particular, a
/// remote parent is never an instruction to download a directory tree.
async fn stage_selection(
    app: &AppHandle,
    remotes: &Remotes,
    edit_sync: &EditSync,
    paths: Vec<String>,
    cwd: Option<String>,
) -> Result<(Vec<String>, Option<String>)> {
    if !paths.iter().any(|p| Location::is_remote(p)) {
        return Ok((paths, cwd));
    }
    let mut inputs = Vec::new();
    for path in paths {
        let remote = RemoteRef::parse(&path).ok_or_else(|| Runner::Tool.item_not_local(&path))?;
        let source = remotes.provider(&remote.remote, Role::Transfer).await?;
        transfer::require_file(source.as_ref(), &remote).await?;
        inputs.push((source, remote));
    }
    let workspace = opened::new_folder(opened::Kind::Workspace, None)?;
    let mut local_paths = Vec::new();
    let mut synced = Vec::new();
    for (source, remote) in inputs {
        let copy = paths::unique_child(&workspace, &staging::leaf_name(&remote, "remote-item"));
        transfer::download_file(source.as_ref(), &remote, &copy).await?;
        opened::private_file(&copy)?;
        local_paths.push(copy.to_string_lossy().into_owned());
        synced.push(Target { copy, remote });
    }
    // Record the downloaded version before even a short-lived command can edit it.
    edit_sync.watch(app, synced);
    Ok((local_paths, Some(workspace.to_string_lossy().into_owned())))
}

#[derive(serde::Deserialize, specta::Type, PartialEq, Clone, Copy)]
#[serde(rename_all = "camelCase")]
pub enum ToolInput {
    Selection,
    Folder,
    None,
}

#[derive(serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ToolRequest {
    mode: RunMode,
    command: String,
    paths: Vec<String>,
    cwd: Option<String>,
    input: ToolInput,
}

#[derive(serde::Deserialize, specta::Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RunMode {
    Direct,
    Capture {
        name: String,
    },
    Terminal {
        terminal: String,
        hold: super::terminal::Hold,
    },
}

pub async fn run(
    app: AppHandle,
    remotes: &Remotes,
    edit_sync: &EditSync,
    request: ToolRequest,
) -> Result<Option<String>> {
    let ToolRequest {
        command,
        paths,
        cwd,
        input,
        mode,
    } = request;
    let (paths, cwd) = if input == ToolInput::Selection {
        stage_selection(&app, remotes, edit_sync, paths, cwd).await?
    } else {
        (paths, cwd)
    };
    jobs::blocking(move || {
        let prepared = Runner::Tool.prepare(&command, &paths, cwd.as_deref(), input)?;
        match mode {
            RunMode::Direct => prepared.spawn(Runner::Tool).map(|()| None),
            RunMode::Capture { name } => {
                let handle = app.clone();
                app.state::<super::capture::Captures>()
                    .start(
                        prepared.command(),
                        name,
                        app.state::<crate::db::Db>().inner().clone(),
                        move || crate::events::emit(&handle, crate::jobs::queue::JournalChanged),
                    )
                    .map(Some)
            }
            RunMode::Terminal { terminal, hold } => {
                super::terminal::run_tool(&prepared.folder, &terminal, &prepared.words, hold)
                    .map(|()| None)
            }
        }
    })
    .await
}

struct Prepared {
    words: Vec<String>,
    folder: PathBuf,
    subject: String,
}

impl Prepared {
    fn command(&self) -> Command {
        let mut cmd = Command::new(&self.words[0]);
        cmd.args(&self.words[1..]).current_dir(&self.folder);
        cmd
    }

    fn spawn(self, runner: Runner) -> Result<()> {
        let mut child = self
            .command()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| runner.failed_to_start(error).at(self.subject))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }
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
        self.prepare(command, paths, cwd, ToolInput::Selection)?
            .spawn(self)
    }

    fn prepare(
        self,
        command: &str,
        paths: &[String],
        cwd: Option<&str>,
        input: ToolInput,
    ) -> Result<Prepared> {
        if command.trim().is_empty() {
            return Err(self.empty());
        }
        let words = self.split(command.trim())?;
        let (targets, folder) = match input {
            ToolInput::Selection => {
                let local = paths
                    .iter()
                    .map(|p| self.local(p))
                    .collect::<Result<Vec<_>>>()?;
                let first = local.first().ok_or_else(|| self.no_items())?;
                let folder = self.folder(cwd, first)?.unwrap_or_else(|| first.clone());
                (local, folder)
            }
            ToolInput::Folder | ToolInput::None => {
                if !paths.is_empty() {
                    return Err(Self::error("This tool does not take a selection.".into()));
                }
                let cwd = cwd.filter(|s| !s.trim().is_empty());
                if input == ToolInput::Folder && cwd.is_none() {
                    return Err(Self::error("Open a local folder first.".into()));
                }
                let folder = self.local(cwd.unwrap_or("~"))?;
                let targets = if input == ToolInput::Folder {
                    vec![folder.clone()]
                } else {
                    if has_placeholders(&words) {
                        return Err(Self::error(
                            "No input tools cannot use path placeholders.".into(),
                        ));
                    }
                    Vec::new()
                };
                (targets, folder)
            }
        };
        let fill = Fill {
            paths: targets
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            name: targets
                .first()
                .and_then(|path| path.file_name())
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            parent: folder.to_string_lossy().into_owned(),
        };
        let subject = fill.paths.first().unwrap_or(&fill.parent).clone();
        let mut filled = fill.apply(&words);
        if input == ToolInput::Selection && !has_placeholders(&words) {
            filled.extend(fill.paths);
        }
        if filled.first().is_none_or(|word| word.trim().is_empty()) {
            return Err(self.empty().at(subject));
        }
        if !folder.is_absolute() || !folder.is_dir() {
            return Err(Self::error(
                "The working folder is unavailable. Choose an existing local folder.".into(),
            )
            .at(fill.parent));
        }
        Ok(Prepared {
            words: filled,
            folder,
            subject,
        })
    }

    /// A local item's path, with `~` expanded.
    fn local(self, path: &str) -> Result<PathBuf> {
        if Location::is_archive(path) || Location::is_remote(path) {
            return Err(self.item_not_local(path));
        }

        if let Some(relative) = path.strip_prefix("~/") {
            return Ok(paths::home()?.join(relative));
        }
        paths::expand(path)
    }

    /// The folder to run from: `cwd` preserved exactly when set,
    /// else the first item's folder.
    fn folder(self, cwd: Option<&str>, first: &Path) -> Result<Option<PathBuf>> {
        let Some(cwd) = cwd.filter(|cwd| !cwd.trim().is_empty()) else {
            return Ok(first.parent().map(Path::to_path_buf));
        };

        let cwd = if cwd.starts_with('/') || cwd.starts_with("~/") {
            cwd
        } else {
            cwd.trim()
        };
        if Location::is_archive(cwd) || Location::is_remote(cwd) {
            return Err(self.folder_not_local(cwd));
        }

        self.local(cwd).map(Some)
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
