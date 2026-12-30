//! Tests for running custom tools and the editor, and their errors.

use super::*;

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

fn error_parts(error: Error) -> (ErrorKind, String, Option<String>) {
    (error.kind, error.message, error.path)
}

fn fill(paths: &[&str], name: &str, parent: &str) -> Fill {
    Fill {
        paths: strings(paths),
        name: name.to_string(),
        parent: parent.to_string(),
    }
}

#[test]
fn an_unclosed_quote_in_a_custom_tool_command_is_an_error_naming_the_quote() {
    for (command, message) in [
        (
            r#"cmd "abc"#,
            "Custom tool command has an unclosed \" quote.",
        ),
        ("cmd 'abc", "Custom tool command has an unclosed ' quote."),
        (
            r#"cmd "abc\"#,
            "Custom tool command has an unclosed \" quote.",
        ),
    ] {
        let error = Runner::Tool.split(command).expect_err("unclosed quote");
        assert_eq!(
            error_parts(error),
            (ErrorKind::Tool, message.to_string(), None)
        );
    }
}

#[test]
fn a_blank_custom_tool_command_is_an_error() {
    for command in ["", "  \t \n "] {
        let error = Runner::Tool.split(command).expect_err("blank command");
        assert_eq!(
            error_parts(error),
            (
                ErrorKind::Tool,
                "Custom tool command is empty.".to_string(),
                None
            )
        );
    }
}

#[test]
fn custom_tool_placeholders_are_detected_anywhere_in_a_token() {
    assert!(has_placeholders(&strings(&["cmd", "--in=%path%"])));
    assert!(has_placeholders(&strings(&["%paths%"])));
    assert!(has_placeholders(&strings(&["x%name%"])));
    assert!(has_placeholders(&strings(&["%parent%/out"])));
    assert!(!has_placeholders(&strings(&[
        "cmd", "%PATH%", "%file%", "%f"
    ])));
}

#[test]
fn a_lone_paths_placeholder_expands_to_one_argument_per_path() {
    let values = fill(&["/a/one.txt", "/a/two words.txt"], "one.txt", "/a");

    assert_eq!(
        values.apply(&strings(&["tool", "%paths%", "--end"])),
        strings(&["tool", "/a/one.txt", "/a/two words.txt", "--end"])
    );
    assert!(fill(&[], "", "").apply(&strings(&["%paths%"])).is_empty());
}

#[test]
fn an_embedded_paths_placeholder_joins_the_paths_with_spaces() {
    let values = fill(&["/a/one.txt", "/a/two words.txt"], "one.txt", "/a");

    assert_eq!(
        values.apply(&strings(&["--files=%paths%"])),
        strings(&["--files=/a/one.txt /a/two words.txt"])
    );
}

#[test]
fn path_name_and_parent_placeholders_use_the_first_item() {
    let values = fill(&["/a/one.txt", "/b/two.txt"], "one.txt", "/a");

    assert_eq!(
        values.apply(&strings(&[
            "%path%",
            "%name%",
            "%parent%/%name%.bak",
            "%parent%"
        ])),
        strings(&["/a/one.txt", "one.txt", "/a/one.txt.bak", "/a"])
    );
}

#[test]
fn tokens_without_known_placeholders_are_left_alone_and_get_no_paths_appended() {
    let values = fill(&["/a/one.txt"], "one.txt", "/a");

    assert_eq!(
        values.apply(&strings(&["tool", "%file%", "-v", "100%"])),
        strings(&["tool", "%file%", "-v", "100%"])
    );
}

#[test]
fn placeholders_inside_a_substituted_path_are_left_alone() {
    let values = fill(&["/tmp/%name%/f.txt"], "f.txt", "/tmp/%name%");

    assert_eq!(
        values.apply(&strings(&[
            "%path%",
            "%parent%",
            "--in=%parent%/%name%",
            "é%path%é"
        ])),
        strings(&[
            "/tmp/%name%/f.txt",
            "/tmp/%name%",
            "--in=/tmp/%name%/f.txt",
            "é/tmp/%name%/f.txté"
        ])
    );
}

#[test]
fn running_a_blank_custom_tool_fails_before_anything_runs() {
    let error = Runner::Tool
        .run("   ", &strings(&["/tmp/x.txt"]), None)
        .expect_err("blank command");

    assert_eq!(
        error_parts(error),
        (
            ErrorKind::Tool,
            "Custom tool command is empty.".to_string(),
            None
        )
    );
}

#[test]
fn running_a_custom_tool_without_paths_fails() {
    let error = Runner::Tool.run("code", &[], None).expect_err("no paths");

    assert_eq!(
        error_parts(error),
        (
            ErrorKind::Tool,
            "Choose at least one local item before running a custom tool.".to_string(),
            None
        )
    );
}

#[test]
fn running_a_custom_tool_on_a_remote_or_archive_item_fails() {
    for path in [
        "remote://nas/docs/a.txt",
        "archive:///tmp/bundle.zip!/readme.txt",
    ] {
        let error = Runner::Tool
            .run("code", &strings(&["/tmp/local.txt", path]), None)
            .expect_err("non-local path");
        assert_eq!(
            error_parts(error),
            (
                ErrorKind::Tool,
                "Custom tools can run on local files and folders only.".to_string(),
                Some(path.to_string())
            )
        );
    }
}

#[test]
fn running_a_custom_tool_from_a_remote_folder_fails() {
    let error = Runner::Tool
        .run(
            "code",
            &strings(&["/tmp/local.txt"]),
            Some(" remote://nas/docs "),
        )
        .expect_err("remote cwd");

    assert_eq!(
        error_parts(error),
        (
            ErrorKind::Tool,
            "Custom tools can run from local folders only.".to_string(),
            Some("remote://nas/docs".to_string())
        )
    );
}

#[test]
fn running_a_custom_tool_with_an_unclosed_quote_fails() {
    let error = Runner::Tool
        .run("\"code", &strings(&["/tmp/x.txt"]), None)
        .expect_err("unclosed quote");

    assert_eq!(error.kind, ErrorKind::Tool);
}

#[test]
fn a_custom_tool_command_of_only_empty_quotes_fails_as_empty_naming_the_first_item() {
    let error = Runner::Tool
        .run("\"\"", &strings(&["/tmp/x.txt", "/tmp/y.txt"]), None)
        .expect_err("empty program");

    assert_eq!(
        error_parts(error),
        (
            ErrorKind::Tool,
            "Custom tool command is empty.".to_string(),
            Some("/tmp/x.txt".to_string())
        )
    );
}

#[test]
fn without_a_cwd_custom_tools_run_in_the_first_items_folder() {
    let folder = |cwd: Option<&str>, first: &str| Runner::Tool.folder(cwd, Path::new(first));

    assert_eq!(
        folder(None, "/tmp/a/b.txt").expect("cwd"),
        Some(PathBuf::from("/tmp/a"))
    );
    assert_eq!(
        folder(Some("   "), "/tmp/a/b.txt").expect("cwd"),
        Some(PathBuf::from("/tmp/a"))
    );
    assert_eq!(folder(None, "/").expect("cwd"), None);
    assert_eq!(folder(None, "b.txt").expect("cwd"), Some(PathBuf::new()));
}

#[test]
fn an_explicit_custom_tool_cwd_preserves_absolute_paths_and_expands_home() {
    let home = paths::home().expect("home directory");
    let folder = |cwd: &str| {
        Runner::Tool
            .folder(Some(cwd), Path::new("/tmp/a/b.txt"))
            .expect("cwd")
    };

    assert_eq!(folder(" /srv/work "), Some(PathBuf::from("/srv/work")));
    assert_eq!(folder("/srv/work "), Some(PathBuf::from("/srv/work ")));
    assert_eq!(folder("~/projects "), Some(home.join("projects ")));
    assert_eq!(folder("~/projects"), Some(home.join("projects")));
    assert_eq!(folder("~"), Some(home));
}

#[test]
fn a_remote_or_archive_custom_tool_cwd_is_rejected() {
    for cwd in ["remote://nas/docs", "archive:///tmp/bundle.zip!/docs"] {
        let error = Runner::Tool
            .folder(Some(cwd), Path::new("/tmp/a/b.txt"))
            .expect_err("non-local cwd");
        assert_eq!(
            error_parts(error),
            (
                ErrorKind::Tool,
                "Custom tools can run from local folders only.".to_string(),
                Some(cwd.to_string())
            )
        );
    }
}

#[test]
fn editor_commands_are_trimmed_and_blank_ones_are_dropped() {
    assert_eq!(editor_command(None), None);
    assert_eq!(editor_command(Some("   ".to_string())), None);
    assert_eq!(
        editor_command(Some("  code -w  ".to_string())),
        Some("code -w".to_string())
    );
}

#[test]
fn editor_errors_name_the_editor() {
    let path = "/tmp/file.txt";
    let not_found = || std::io::Error::new(std::io::ErrorKind::NotFound, "not found");
    let cases = [
        (
            Runner::Editor.failed_to_start(not_found()).at(path),
            "Unable to run editor: not found",
        ),
        (Runner::Editor.empty().at(path), "Editor command is empty."),
        (
            Runner::Editor.no_items().at(path),
            "Choose at least one local item before running a editor.",
        ),
        (
            Runner::Editor.item_not_local(path),
            "Editors can run on local files and folders only.",
        ),
        (
            Runner::Editor.folder_not_local(path),
            "Editors can run from local folders only.",
        ),
        (
            Runner::Editor.unclosed('"').at(path),
            "Editor command has an unclosed \" quote.",
        ),
    ];

    for (error, message) in cases {
        assert_eq!(
            error_parts(error),
            (ErrorKind::Tool, message.to_string(), Some(path.to_string()))
        );
    }

    assert_eq!(
        Runner::Tool.failed_to_start(not_found()).message,
        "Unable to run custom tool: not found"
    );
}

#[test]
fn an_editor_command_of_only_empty_quotes_fails_naming_the_file() {
    let error = run_editor("\"\"", Path::new("/tmp/file.txt")).expect_err("empty program");

    assert_eq!(
        error_parts(error),
        (
            ErrorKind::Tool,
            "Editor command is empty.".to_string(),
            Some("/tmp/file.txt".to_string())
        )
    );
}

#[test]
fn folder_inputs_set_cwd_without_implicit_arguments() {
    let root = crate::backend::scratch::Scratch::new("tool-folder");
    let path = root.join("two words ");
    std::fs::create_dir(root.join("two words")).unwrap();
    std::fs::create_dir(&path).unwrap();
    let cwd = path.to_str();
    let prepare = |cmd| {
        Runner::Tool
            .prepare(cmd, &[], cwd, ToolInput::Folder)
            .unwrap()
    };
    let selection = Runner::Tool
        .prepare(
            "cat %parent% %name%",
            &[path.join("sub.txt").display().to_string()],
            cwd,
            ToolInput::Selection,
        )
        .unwrap();
    assert_eq!(selection.folder, path);
    assert_eq!(selection.words, ["cat", cwd.unwrap(), "sub.txt"]);
    let git = prepare("git status");
    assert_eq!(git.words, ["git", "status"]);
    assert_eq!(git.folder, path);
    assert_eq!(prepare("code %path%").words, ["code", cwd.unwrap()]);
    assert_eq!(
        Runner::Tool
            .prepare("x", &[cwd.unwrap().into()], Some("/"), ToolInput::Selection)
            .unwrap()
            .words,
        ["x", cwd.unwrap()]
    );
}

#[test]
fn no_input_uses_home_or_an_existing_local_directory() {
    let prepare = |cmd, cwd| Runner::Tool.prepare(cmd, &[], cwd, ToolInput::None);
    assert_eq!(
        prepare("btop", None).unwrap().folder,
        paths::home().unwrap()
    );
    assert_eq!(prepare("btop", Some("/")).unwrap().words, ["btop"]);
    assert!(prepare("btop %name%", None).is_err());
    assert!(prepare("btop", Some("remote://s/path")).is_err());
    assert!(prepare("btop", Some("/does-not-exist-phyle-tool-test")).is_err());
}
