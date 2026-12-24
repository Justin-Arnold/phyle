//! Opens the user's own terminal in a local folder.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::error::{Error, ErrorKind, Result};

use super::tokenize::{self, Unsplittable};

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
    "ptyxis",
    "kgx",
    "xfce4-terminal",
    "tilix",
    "xterm",
];

/// Opens a terminal in `dir`.
///
/// `command` is the terminal command from settings, split into words as a
/// shell would, quotes included, with `{dir}` replaced by the folder in each
/// word: `alacritty --working-directory {dir}`. One that can't be split is
/// refused, saying why. Without one, or when it doesn't start, it tries
/// `xdg-terminal-exec`, then `$TERMINAL`, then a list of common terminals,
/// each started in the folder.
pub fn open(dir: String, command: Option<String>) -> Result<()> {
    let folder = Path::new(&dir);
    if !folder.is_dir() {
        return Err(Error::new(
            ErrorKind::NotAFolder,
            "A terminal can only open in a local folder.",
        )
        .at(dir));
    }

    for words in candidates(&dir, command.as_deref())? {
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

    let message = if set(command.as_deref()).is_some() {
        "Neither the terminal command in Settings nor any other terminal could be started."
    } else {
        "No terminal could be started. Set a terminal command in Settings, such as `alacritty --working-directory {dir}`."
    };
    Err(Error::new(ErrorKind::TerminalUnavailable, message).at(dir))
}

/// The terminal command set in Settings, unless it's blank.
fn set(command: Option<&str>) -> Option<&str> {
    command.map(str::trim).filter(|command| !command.is_empty())
}

/// The command lines to try, in order. A set command that can't be split
/// is an error.
fn candidates(dir: &str, command: Option<&str>) -> Result<Vec<Vec<String>>> {
    let set = match set(command).map(tokenize::split) {
        None | Some(Err(Unsplittable::Empty)) => None,
        Some(Ok(words)) => Some(
            words
                .iter()
                .map(|word| word.replace("{dir}", dir))
                .collect(),
        ),
        Some(Err(Unsplittable::Unclosed(quote))) => {
            return Err(Error::new(
                ErrorKind::TerminalUnavailable,
                format!("The terminal command in Settings has an unclosed {quote} quote."),
            ))
        }
    };
    let terminal = std::env::var("TERMINAL")
        .ok()
        .map(|terminal| terminal.trim().to_string())
        .filter(|terminal| !terminal.is_empty());

    Ok(set
        .into_iter()
        .chain([vec!["xdg-terminal-exec".to_string()]])
        .chain(terminal.map(|terminal| vec![terminal]))
        .chain(KNOWN_TERMINALS.iter().map(|&name| match name {
            // A running terminal server may have a different working directory.
            // Ptyxis only applies --working-directory to an explicit action.
            "ptyxis" => vec![
                name.to_string(),
                "--new-window".to_string(),
                format!("--working-directory={dir}"),
            ],
            "kgx" | "xfce4-terminal" | "tilix" => {
                vec![name.to_string(), format!("--working-directory={dir}")]
            }
            _ => vec![name.to_string()],
        }))
        .collect())
}

#[cfg(test)]
mod tests;
