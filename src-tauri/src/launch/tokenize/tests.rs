//! Tests for splitting command lines.

use super::*;

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

fn words(line: &str) -> Vec<String> {
    split(line).expect("split")
}

#[test]
fn splitting_a_custom_tool_command_separates_on_any_whitespace() {
    assert_eq!(
        words("  code\t--wait \n --new-window  "),
        strings(&["code", "--wait", "--new-window"])
    );
}

#[test]
fn quoted_custom_tool_arguments_keep_their_spaces() {
    assert_eq!(
        words(r#""my editor" 'two words' plain"#),
        strings(&["my editor", "two words", "plain"])
    );
}

#[test]
fn adjacent_quoted_and_plain_text_join_into_one_argument() {
    assert_eq!(
        words(r#"--name="a b"c 'x'"y""#),
        strings(&["--name=a bc", "xy"])
    );
}

#[test]
fn empty_quotes_make_an_empty_argument() {
    assert_eq!(words(r#"cmd "" ''"#), strings(&["cmd", "", ""]));
    assert_eq!(words(r#""""#), strings(&[""]));
}

#[test]
fn a_backslash_outside_quotes_escapes_the_next_character() {
    assert_eq!(words(r#"a\ b c\"d \\e"#), strings(&["a b", "c\"d", "\\e"]));
}

#[test]
fn a_backslash_inside_double_quotes_escapes_the_next_character() {
    assert_eq!(
        words(r#""say \"hi\" \\ back" "C:\path""#),
        strings(&["say \"hi\" \\ back", "C:path"])
    );
}

#[test]
fn a_backslash_inside_single_quotes_is_kept() {
    assert_eq!(words(r#"'a\b' 'c\"d'"#), strings(&["a\\b", "c\\\"d"]));
}

#[test]
fn a_trailing_backslash_is_kept_literally() {
    assert_eq!(words("abc\\"), strings(&["abc\\"]));
}
