//! Tests for the terminal command lines tried.

use super::*;

fn candidates_of(dir: &str, command: Option<&str>) -> Vec<Vec<String>> {
    candidates(dir, command).expect("candidates")
}

#[test]
fn a_set_command_comes_first_with_the_folder_filled_in() {
    let candidates = candidates_of(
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
fn a_set_command_keeps_a_quoted_argument_whole() {
    let candidates = candidates_of(
        "/home/me/My Files",
        Some(r#"wezterm start --cwd {dir} -- bash -c 'echo "hi there"; exec bash'"#),
    );

    assert_eq!(
        candidates[0],
        vec![
            "wezterm",
            "start",
            "--cwd",
            "/home/me/My Files",
            "--",
            "bash",
            "-c",
            r#"echo "hi there"; exec bash"#,
        ]
    );
}

#[test]
fn a_set_command_with_an_unclosed_quote_is_refused_saying_so() {
    let error =
        candidates("/tmp", Some(r#"kitty --title "unfinished"#)).expect_err("an unclosed quote");

    assert_eq!(error.kind, ErrorKind::TerminalUnavailable);
    assert_eq!(
        error.message,
        "The terminal command in Settings has an unclosed \" quote."
    );
}

#[test]
fn a_blank_command_falls_through_to_the_defaults() {
    let candidates = candidates_of("/tmp", Some("   "));

    assert_eq!(candidates[0], vec!["xdg-terminal-exec"]);
    assert!(candidates.iter().any(|words| words == &vec!["alacritty"]));
}

#[test]
fn a_missing_folder_is_refused() {
    let error = open("/nonexistent/phyle-test".to_string(), None).expect_err("missing folder");

    assert_eq!(error.kind, ErrorKind::NotAFolder);
}
