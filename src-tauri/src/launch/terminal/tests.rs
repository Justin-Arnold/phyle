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

#[test]
fn more_desktop_terminals_follow_gnome_terminal_and_precede_xterm() {
    let list = candidates_of("/tmp/My Files", Some("custom"));
    let programs: Vec<_> = list.iter().map(|words| words[0].as_str()).collect();
    assert_eq!(&programs[..2], &["custom", "xdg-terminal-exec"]);
    assert!(programs.ends_with(&[
        "gnome-terminal",
        "ptyxis",
        "kgx",
        "xfce4-terminal",
        "tilix",
        "xterm"
    ]));
    assert_eq!(
        list[list.len() - 5][1..],
        ["--new-window", "--working-directory=/tmp/My Files"]
    );
    for words in &list[list.len() - 4..list.len() - 1] {
        assert_eq!(words[1..], ["--working-directory=/tmp/My Files"]);
    }
}

#[test]
fn tool_arguments_are_passed_separately() {
    let tool = ["echo", "a b", "$(ignored)", "a'b"].map(String::from);
    let argv = invocation(vec!["alacritty".into()], &tool, Hold::Never).unwrap();
    assert_eq!(argv[1], "-e");
    assert_eq!(&argv[2..], &tool);
    let held = invocation(vec!["kitty".into()], &tool, Hold::Always).unwrap();
    assert_eq!(&held[7..], &tool);
    assert!(!held[4].contains(&tool[2]));
    assert!(invocation(vec!["unknown".into()], &tool, Hold::Always).is_none());
}

#[test]
fn hold_waits_only_when_requested_and_preserves_the_exit_code() {
    for (mode, code, prompt) in [
        ("failure", 0, false),
        ("failure", 3, true),
        ("always", 0, true),
    ] {
        let output = Command::new("sh")
            .args([
                "-c",
                HOLD_SCRIPT,
                "tool",
                mode,
                "sh",
                "-c",
                &format!("exit {code}"),
            ])
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(code));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).contains("Press Enter"),
            prompt
        );
    }
}
