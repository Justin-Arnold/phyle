//! Opens the user's own terminal in a local folder.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::{Error, ErrorKind, Result};

use super::tokenize;

/// Terminals tried, in order, when no command is set and neither
/// `xdg-terminal-exec` nor `$TERMINAL` is available. Each opens in the
/// folder it's started in.
const KNOWN_TERMINALS: &[&str] = &[
    "alacritty",
    "kitty",
    "foot",
    "wezterm",
    "ghostty",
    "konsole",
    "gnome-terminal",
    "xterm",
];

/// Opens a terminal in `dir`.
///
/// `command` is the terminal command from settings, split into words as a
/// shell would, quotes included, with `{dir}` replaced by the folder in each
/// word: `alacritty --working-directory {dir}`. Without one, or when it
/// can't be split, it tries `xdg-terminal-exec`, then `$TERMINAL`, then a
/// list of common terminals, each started in the folder.
pub fn open(dir: String, command: Option<String>) -> Result<()> {
    let folder = Path::new(&dir);
    if !folder.is_dir() {
        return Err(Error::new(
            ErrorKind::NotAFolder,
            "A terminal can only open in a local folder.",
        )
        .at(dir));
    }

    for words in candidates(&dir, command.as_deref()) {
        let Some((program, args)) = words.split_first() else {
            continue;
        };
        let started = Command::new(program)
            .args(args)
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();

        if let Ok(mut child) = started {
            // Reap it when it exits, so it doesn't linger as a zombie.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
    }

    Err(Error::new(
        ErrorKind::TerminalUnavailable,
        "No terminal could be started. Set a terminal command in Settings, such as `alacritty --working-directory {dir}`.",
    )
    .at(dir))
}

/// The command lines to try, in order.
fn candidates(dir: &str, command: Option<&str>) -> Vec<Vec<String>> {
    let set = command
        .map(str::trim)
        .filter(|command| !command.is_empty())
        .and_then(|command| tokenize::split(command).ok())
        .map(|words| {
            words
                .iter()
                .map(|word| word.replace("{dir}", dir))
                .collect()
        });
    let terminal = std::env::var("TERMINAL")
        .ok()
        .map(|terminal| terminal.trim().to_string())
        .filter(|terminal| !terminal.is_empty());

    set.into_iter()
        .chain([vec!["xdg-terminal-exec".to_string()]])
        .chain(terminal.map(|terminal| vec![terminal]))
        .chain(KNOWN_TERMINALS.iter().map(|name| vec![name.to_string()]))
        .collect()
}

#[cfg(test)]
mod tests;
