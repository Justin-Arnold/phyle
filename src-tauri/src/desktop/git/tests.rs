//! Tests for describing git status.

use super::*;

#[test]
fn labels_common_git_status_codes() {
    assert_eq!(describe(&[]), "Clean");
    assert_eq!(describe(&[" M src/main.rs"]), "Modified");
    assert_eq!(describe(&["A  src/main.rs"]), "Added");
    assert_eq!(describe(&["?? scratch.txt"]), "Untracked");
    assert_eq!(describe(&["UU src/main.rs"]), "Conflict");
    assert_eq!(
        describe(&[" M src/main.rs", "A  src/lib.rs"]),
        "Contains 2 changes",
    );
}

#[test]
fn pathspec_is_relative_to_git_command_directory() {
    assert_eq!(
        pathspec(Path::new("/repo/src/components/PreviewPanel.vue"), false),
        "PreviewPanel.vue",
    );
    assert_eq!(pathspec(Path::new("/repo/src/components"), true), ".");
}
