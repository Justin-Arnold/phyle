//! Opens the user's own terminal in a local folder.

use std::path::Path;
use std::process::{Command, Stdio};

use crate::fs::models::{FsError, FsResult};

/// Terminals tried, in order, when no command is set and neither
/// `xdg-terminal-exec` nor `$TERMINAL` is available. Each opens in the
/// folder it's started in.
const FALLBACK_TERMINALS: &[&str] = &[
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
/// `command` is the terminal command from settings, split on whitespace, with
/// `{dir}` replaced by the folder, e.g. `alacritty --working-directory {dir}`.
/// Without one, it tries `xdg-terminal-exec`, then `$TERMINAL`, then a list of
/// common terminals, each started in the folder.
#[tauri::command]
pub fn open_terminal(dir: String, command: Option<String>) -> FsResult<()> {
    let folder = Path::new(&dir);
    if !folder.is_dir() {
        return Err(FsError::new(
            "not_a_directory",
            "A terminal can only open in a local folder.",
            Some(dir),
        ));
    }

    for words in candidate_commands(&dir, command.as_deref()) {
        let Some((program, args)) = words.split_first() else {
            continue;
        };
        let spawned = Command::new(program)
            .args(args)
            .current_dir(folder)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();

        if let Ok(mut child) = spawned {
            // Reap it when it exits, so it doesn't linger as a zombie.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(());
        }
    }

    Err(FsError::new(
        "terminal_unavailable",
        "No terminal could be started. Set a terminal command in Settings, such as `alacritty --working-directory {dir}`.",
        Some(dir),
    ))
}

fn candidate_commands(dir: &str, command: Option<&str>) -> Vec<Vec<String>> {
    let mut candidates = Vec::new();

    if let Some(template) = command.map(str::trim).filter(|value| !value.is_empty()) {
        candidates.push(
            template
                .split_whitespace()
                .map(|word| word.replace("{dir}", dir))
                .collect(),
        );
    }

    candidates.push(vec!["xdg-terminal-exec".to_string()]);

    if let Some(terminal) = std::env::var("TERMINAL")
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
    {
        candidates.push(vec![terminal]);
    }

    candidates.extend(FALLBACK_TERMINALS.iter().map(|name| vec![name.to_string()]));
    candidates
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_command_comes_first_with_the_folder_filled_in() {
        let candidates = candidate_commands(
            "/home/me/My Files",
            Some("  alacritty --working-directory {dir} "),
        );

        assert_eq!(
            candidates[0],
            vec!["alacritty", "--working-directory", "/home/me/My Files"]
        );
        assert_eq!(candidates[1], vec!["xdg-terminal-exec"]);
    }

    #[test]
    fn a_blank_command_falls_through_to_the_defaults() {
        let candidates = candidate_commands("/tmp", Some("   "));

        assert_eq!(candidates[0], vec!["xdg-terminal-exec"]);
        assert!(candidates.iter().any(|words| words == &vec!["alacritty"]));
    }

    #[test]
    fn a_missing_folder_is_refused() {
        let error =
            open_terminal("/nonexistent/phyle-test".to_string(), None).expect_err("missing folder");

        assert_eq!(error.code, "not_a_directory");
    }
}
