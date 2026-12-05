//! Tests for the terminal command lines tried.

use super::*;

#[test]
fn a_set_command_comes_first_with_the_folder_filled_in() {
    let candidates = candidates(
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
    let candidates = candidates(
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
fn a_set_command_with_an_unclosed_quote_falls_through_to_the_defaults() {
    let candidates = candidates("/tmp", Some(r#"kitty --title "unfinished"#));

    assert_eq!(candidates[0], vec!["xdg-terminal-exec"]);
}

#[test]
fn a_blank_command_falls_through_to_the_defaults() {
    let candidates = candidates("/tmp", Some("   "));

    assert_eq!(candidates[0], vec!["xdg-terminal-exec"]);
    assert!(candidates.iter().any(|words| words == &vec!["alacritty"]));
}

#[test]
fn a_missing_folder_is_refused() {
    let error = open("/nonexistent/phyle-test".to_string(), None).expect_err("missing folder");

    assert_eq!(error.kind, ErrorKind::NotAFolder);
}
