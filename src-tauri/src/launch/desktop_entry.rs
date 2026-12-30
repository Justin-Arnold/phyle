//! Installed applications, from their `.desktop` files: where those live,
//! what they say, and the command line their `Exec` key gives for a file.

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// One application's desktop entry.
#[derive(Debug, Clone)]
pub struct DesktopEntry {
    /// The desktop file's ID, such as `org.gnome.TextEditor.desktop`.
    pub id: String,
    pub name: String,
    pub exec_line: String,
    pub icon: Option<String>,
    pub file: PathBuf,
    /// The MIME types it opens.
    pub opens: Vec<String>,
    /// `NoDisplay`: kept out of menus, but still an app that can open files.
    pub unlisted: bool,
}

impl DesktopEntry {
    /// Every installed application, each id once (the first folder wins),
    /// sorted by name ignoring case.
    pub fn installed() -> Vec<Self> {
        Self::installed_in(&application_dirs())
    }

    fn installed_in(dirs: &[PathBuf]) -> Vec<Self> {
        let mut seen = HashSet::new();
        let mut entries = dirs
            .iter()
            .flat_map(|dir| desktop_files_in(dir, None))
            // A hidden user override masks an entry from a later directory.
            .filter(|(id, _)| seen.insert(id.clone()))
            .filter_map(|(id, file)| Self::read_as(&file, id))
            .collect::<Vec<_>>();

        entries.sort_by_key(|entry| (entry.name.to_lowercase(), entry.id.clone()));
        entries
    }

    /// Resolve only a desktop ID. Respect the same directory precedence
    /// (including hidden overrides) as the app list.
    pub fn by_id(id: &str) -> Option<Self> {
        Self::by_id_in(&application_dirs(), id)
    }

    fn by_id_in(dirs: &[PathBuf], id: &str) -> Option<Self> {
        if !id.ends_with(".desktop") || Path::new(id).file_name()?.to_str()? != id {
            return None;
        }
        let (id, file) = dirs
            .iter()
            .flat_map(|dir| desktop_files_in(dir, Some(id)))
            .next()?;
        Self::read_as(&file, id)
    }

    fn read_as(file: &Path, id: String) -> Option<Self> {
        let mut entry = Self::read(file)?;
        entry.id = id;
        Some(entry)
    }

    /// The entry in the desktop file at `file`.
    pub fn read(file: &Path) -> Option<Self> {
        Self::parse(file, &std::fs::read_to_string(file).ok()?)
    }

    /// The application `text` describes, as the desktop file at `file`.
    /// `None` for a hidden entry, one that isn't an `Application`, or one
    /// without an `Exec` line.
    pub fn parse(file: &Path, text: &str) -> Option<Self> {
        let keys = entry_keys(text);
        let flag = |key: &str| {
            keys.get(key)
                .is_some_and(|value| value.eq_ignore_ascii_case("true"))
        };

        let is_application = keys.get("Type").is_none_or(|kind| kind == "Application");

        if !is_application || flag("Hidden") {
            return None;
        }

        let exec = keys.get("Exec")?.trim().to_string();

        if exec.is_empty() {
            return None;
        }

        let name = keys
            .get("Name")
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .or_else(|| file.file_stem().and_then(OsStr::to_str).map(str::to_string))?;
        let id = file.file_name().and_then(OsStr::to_str)?.to_string();
        let opens = keys
            .get("MimeType")
            .map(|types| {
                types
                    .split(';')
                    .map(str::trim)
                    .filter(|mime_type| !mime_type.is_empty())
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();

        Some(Self {
            id,
            name,
            exec_line: exec,
            icon: keys.get("Icon").filter(|value| !value.is_empty()).cloned(),
            file: file.to_path_buf(),
            opens,
            unlisted: flag("NoDisplay"),
        })
    }

    /// Catch-all handlers belong in Other apps.
    pub fn handles(&self, mime_type: &str) -> bool {
        self.opens.iter().any(|listed| {
            listed == mime_type
                || (listed != "*/*"
                    && (gio::content_type_equals(listed, mime_type)
                        || super::file_types::canonical(listed) == mime_type))
        })
    }

    /// Only standalone list field codes can accept an entire selection.
    pub fn accepts_many(&self) -> bool {
        split_exec(&self.exec_line)
            .iter()
            .any(|word| matches!(word.as_str(), "%F" | "%U"))
    }

    pub fn command_for(&self, paths: &[&Path]) -> Vec<String> {
        expand(&split_exec(&self.exec_line), paths)
    }
}

/// The unlocalised keys of the `[Desktop Entry]` group; a repeated key keeps
/// its last value. Spaces around the `=` are allowed, as the spec and GLib
/// allow them.
fn entry_keys(text: &str) -> HashMap<String, String> {
    let mut in_entry = false;
    let mut keys = HashMap::new();

    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }

        if line.starts_with('[') && line.ends_with(']') {
            in_entry = line == "[Desktop Entry]";
            continue;
        }

        let Some((key, value)) = line.split_once('=').filter(|_| in_entry) else {
            continue;
        };

        if !key.contains('[') {
            keys.insert(key.trim_end().to_string(), value.trim().to_string());
        }
    }

    keys
}

/// The folders holding desktop files, most personal first: the user's data
/// folder, `$XDG_DATA_DIRS`, then the Flatpak exports. Each folder once.
fn application_dirs() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let mut dirs = Vec::new();

    match std::env::var_os("XDG_DATA_HOME") {
        Some(data_home) => dirs.push(PathBuf::from(data_home).join("applications")),
        None => dirs.extend(
            home.iter()
                .map(|home| home.join(".local/share/applications")),
        ),
    }

    let data_dirs = std::env::var_os("XDG_DATA_DIRS")
        .map(|value| value.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    dirs.extend(
        data_dirs
            .split(':')
            .filter(|dir| !dir.trim().is_empty())
            .map(|dir| PathBuf::from(dir).join("applications")),
    );

    dirs.extend(
        home.iter()
            .map(|home| home.join(".local/share/flatpak/exports/share/applications")),
    );
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));

    let mut seen = HashSet::new();
    dirs.retain(|dir| seen.insert(dir.clone()));
    dirs
}

/// Desktop IDs join the components under an applications folder with
/// hyphens. Visit direct files first, then subfolders in name order, so
/// a flat override wins consistently. Never descend through directory links.
fn desktop_files_in(root: &Path, wanted: Option<&str>) -> Vec<(String, PathBuf)> {
    let mut files = Vec::new();
    let mut pending = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        // Icon and launch lookups usually need only one stat per root.
        if let Some(id) = wanted {
            let Some(rest) = id.strip_prefix(&prefix) else {
                continue;
            };
            let file = dir.join(rest);
            if file.is_file() {
                return vec![(id.to_owned(), file)];
            }
            if !rest.contains('-') {
                continue;
            }
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut children = Vec::new();
        for entry in entries.flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                let next = format!("{prefix}{name}-");
                if wanted.is_none_or(|id| id.starts_with(&next)) {
                    children.push((entry.path(), next));
                }
            } else if wanted.is_none() && name.ends_with(".desktop") && entry.path().is_file() {
                files.push((format!("{prefix}{name}"), entry.path()));
            }
        }
        children.sort_unstable();
        pending.extend(children.into_iter().rev());
    }
    files
}

/// Splits an `Exec` value into words. Single and double quotes group text
/// and a backslash escapes the next character, in quotes or out; empty
/// words are dropped and an unclosed quote runs to the end.
fn split_exec(exec: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quote = None;
    let mut chars = exec.chars();

    while let Some(character) = chars.next() {
        match (quote, character) {
            (Some(open), character) if character == open => quote = None,
            (_, '\\') => word.extend(chars.next()),
            (Some(_), character) => word.push(character),
            (None, '\'' | '"') => quote = Some(character),
            (None, character) if character.is_whitespace() => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            (None, character) => word.push(character),
        }
    }

    if !word.is_empty() {
        words.push(word);
    }

    words
}

fn file_uri(path: &Path) -> String {
    url::Url::from_file_path(path)
        .map(|url| url.to_string())
        .unwrap_or_else(|_| path.to_string_lossy().into_owned())
}

/// Expand field codes once. Each path is a separate argument, including
/// paths with quotes, whitespace, or percent signs of their own.
fn expand(words: &[String], paths: &[&Path]) -> Vec<String> {
    let Some(first) = paths.first() else {
        return Vec::new();
    };
    let path_text = first.to_string_lossy().into_owned();
    let mut has_file = false;
    let mut command = Vec::new();

    for word in words {
        if matches!(word.as_str(), "%F" | "%U") {
            has_file = true;
            command.extend(paths.iter().map(|path| {
                if word == "%U" {
                    file_uri(path)
                } else {
                    path.to_string_lossy().into_owned()
                }
            }));
            continue;
        }
        if matches!(word.as_str(), "%i" | "%c" | "%k") {
            continue;
        }

        let mut filled = String::new();
        let mut chars = word.chars();

        while let Some(character) = chars.next() {
            if character != '%' {
                filled.push(character);
                continue;
            }

            match chars.next() {
                Some('f' | 'F') => {
                    filled.push_str(&path_text);
                    has_file = true;
                }
                Some('u' | 'U') => {
                    filled.push_str(&file_uri(first));
                    has_file = true;
                }
                // `%%`, or a `%` at the end.
                Some('%') | None => filled.push('%'),
                Some(_) => {}
            }
        }

        if !filled.is_empty() {
            command.push(filled);
        }
    }

    if !has_file {
        command.push(path_text);
    }

    command
}

#[cfg(test)]
mod tests;
