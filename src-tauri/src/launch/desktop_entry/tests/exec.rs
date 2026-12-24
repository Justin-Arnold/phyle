//! `Exec` lines: splitting them, and filling their field codes.

use super::*;

fn expanded(exec: &str, path: &str) -> Vec<String> {
    expand(&split_exec(exec), &[Path::new(path)])
}

#[test]
fn expands_desktop_exec_file_field_codes() {
    assert_eq!(
        expanded(
            "demo-app --new-window %f %i %c %k",
            "/tmp/file with spaces.txt"
        ),
        strings(&["demo-app", "--new-window", "/tmp/file with spaces.txt"])
    );
}

#[test]
fn appends_path_when_desktop_exec_has_no_file_field_code() {
    assert_eq!(
        expanded("demo-app --flag", "/tmp/image.png"),
        strings(&["demo-app", "--flag", "/tmp/image.png"])
    );
}

#[test]
fn an_entry_fills_its_own_exec_line() {
    let entry = with_mime_types(&[]);

    assert_eq!(
        entry.command_for(&[Path::new("/tmp/a.txt")]),
        strings(&["app", "/tmp/a.txt"])
    );
}

#[test]
fn exec_lines_split_on_any_whitespace() {
    assert_eq!(
        split_exec("  app\t--a   --b %f  "),
        strings(&["app", "--a", "--b", "%f"])
    );
    assert!(split_exec("").is_empty());
    assert!(split_exec("   ").is_empty());
}

#[test]
fn quoted_exec_arguments_keep_their_spaces_and_join_adjacent_text() {
    assert_eq!(
        split_exec(r#""/opt/My App/bin/app" 'two words' --opt="x y"z"#),
        strings(&["/opt/My App/bin/app", "two words", "--opt=x yz"])
    );
}

#[test]
fn a_backslash_escapes_the_next_character_inside_either_quote_and_outside() {
    assert_eq!(
        split_exec(r#""a\"b" 'c\'d' e\ f"#),
        strings(&["a\"b", "c'd", "e f"])
    );
}

#[test]
fn a_trailing_exec_backslash_and_empty_quotes_produce_nothing() {
    assert_eq!(split_exec("abc\\"), strings(&["abc"]));
    assert_eq!(split_exec(r#"app "" ''"#), strings(&["app"]));
}

#[test]
fn an_unclosed_exec_quote_runs_to_the_end_of_the_line() {
    assert_eq!(
        split_exec(r#"app "unclosed arg"#),
        strings(&["app", "unclosed arg"])
    );
}

#[test]
fn upper_and_lower_file_codes_insert_the_path() {
    assert_eq!(
        expanded("app %F", "/tmp/a b.txt"),
        strings(&["app", "/tmp/a b.txt"])
    );
    assert_eq!(
        expanded("app --file=%f", "/tmp/a.txt"),
        strings(&["app", "--file=/tmp/a.txt"])
    );
}

#[test]
fn upper_and_lower_url_codes_insert_a_file_uri() {
    assert_eq!(
        expanded("app %u", "/tmp/a.txt"),
        strings(&["app", "file:///tmp/a.txt"])
    );
    assert_eq!(
        expanded("app --uri=%U", "/tmp/a.txt"),
        strings(&["app", "--uri=file:///tmp/a.txt"])
    );
    assert_eq!(
        expanded("app %f %u", "/tmp/a.txt"),
        strings(&["app", "/tmp/a.txt", "file:///tmp/a.txt"])
    );
}

#[test]
fn a_url_code_keeps_the_percent_escapes_of_the_file_uri() {
    assert_eq!(
        expanded("app %u", "/tmp/a b.txt"),
        strings(&["app", "file:///tmp/a%20b.txt"])
    );
}

#[test]
fn a_url_code_falls_back_to_the_plain_path_when_it_has_no_file_uri() {
    assert_eq!(
        expanded("app %u", "relative/a.txt"),
        strings(&["app", "relative/a.txt"])
    );
}

#[test]
fn icon_caption_and_location_codes_are_dropped_or_stripped() {
    assert_eq!(
        expanded("app %i %c %k --icon=%i --name=%c %f", "/tmp/a.txt"),
        strings(&["app", "--icon=", "--name=", "/tmp/a.txt"])
    );
}

#[test]
fn other_field_codes_are_stripped_and_a_double_percent_becomes_one() {
    assert_eq!(
        expanded("app %d --x%n 100%% 50% %f", "/tmp/a.txt"),
        strings(&["app", "--x", "100%", "50%", "/tmp/a.txt"])
    );
}

#[test]
fn a_percent_sign_in_the_file_path_is_kept() {
    assert_eq!(
        expanded("app %f", "/tmp/50%off.txt"),
        strings(&["app", "/tmp/50%off.txt"])
    );
    assert_eq!(
        expanded("app", "/tmp/50%off.txt"),
        strings(&["app", "/tmp/50%off.txt"])
    );
}

#[test]
fn a_code_inside_the_substituted_file_path_is_left_alone() {
    assert_eq!(
        expanded("app %f", "/tmp/%u.txt"),
        strings(&["app", "/tmp/%u.txt"])
    );
}

#[test]
fn a_double_percent_before_f_is_a_percent_and_an_f() {
    assert_eq!(
        expanded("app %%f", "/tmp/a.txt"),
        strings(&["app", "%f", "/tmp/a.txt"])
    );
}

#[test]
fn lists_are_expanded_into_individual_arguments_in_order() {
    let paths = [Path::new("/tmp/a b"), Path::new("/tmp/50%u's")];
    let mut app = with_mime_types(&[]);
    app.exec_line = "player --files %F --end".into();
    assert!(app.accepts_many());
    assert_eq!(
        app.command_for(&paths),
        ["player", "--files", "/tmp/a b", "/tmp/50%u's", "--end"]
    );
    app.exec_line = "player %U".into();
    assert!(app.accepts_many());
    assert_eq!(
        app.command_for(&paths),
        ["player", "file:///tmp/a%20b", "file:///tmp/50%25u's"]
    );
}

#[test]
fn single_and_missing_codes_require_separate_launches() {
    let mut app = with_mime_types(&[]);
    for command in ["app %u", "app %f", "app", "app %%F", "app --value=%U"] {
        app.exec_line = command.into();
        assert!(!app.accepts_many(), "{command}");
    }
}
