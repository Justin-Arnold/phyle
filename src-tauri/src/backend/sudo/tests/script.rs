use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::runner::exited;
use crate::backend::scratch::Scratch;
use crate::backend::sudo::runner::{Call, Output};
use crate::backend::sudo::script::{carried, CARRY_SCRIPT};
use crate::error::ErrorKind;

fn run_carry(
    action: &str,
    overwrite: bool,
    source: &Path,
    destination: &Path,
    always_stage: bool,
) -> Output {
    run_carry_with(action, overwrite, source, destination, always_stage, None)
}

/// Runs the script with `tools` first on `PATH`, when given.
fn run_carry_with(
    action: &str,
    overwrite: bool,
    source: &Path,
    destination: &Path,
    always_stage: bool,
    tools: Option<&Path>,
) -> Output {
    let mut command = Command::new("sh");
    if let Some(tools) = tools {
        let path = std::env::var_os("PATH").unwrap_or_default();
        let mut folders = vec![tools.to_path_buf()];
        folders.extend(std::env::split_paths(&path));
        command.env("PATH", std::env::join_paths(folders).expect("join PATH"));
    }

    let output = command
        .arg("-c")
        .arg(CARRY_SCRIPT)
        .arg("phyle-carry-test")
        .arg(action)
        .arg(if overwrite { "1" } else { "0" })
        .arg(source)
        .arg(destination)
        .arg(destination.parent().expect("destination parent"))
        .arg(if always_stage { "1" } else { "0" })
        .output()
        .expect("run the carry script");

    Output {
        status: output.status,
        stdout: output.stdout,
        stderr: output.stderr,
    }
}

fn stages(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .expect("read test folder")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".phyle-stage."))
        })
        .collect()
}

#[test]
fn a_staged_copy_replaces_only_once_complete_and_leaves_no_stage() {
    let folder = Scratch::new("sudo-copy");
    let source = folder.join("source with spaces.txt");
    let destination = folder.join("destination with spaces.txt");
    fs::write(&source, b"complete replacement").expect("write source");
    fs::write(&destination, b"original destination").expect("write destination");

    let output = run_carry("copy", true, &source, &destination, true);

    assert!(output.status.success(), "{}", output.stderr());
    assert_eq!(
        fs::read(&destination).expect("read destination"),
        b"complete replacement"
    );
    assert_eq!(
        fs::read(&source).expect("source remains"),
        b"complete replacement"
    );
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_failed_staged_copy_keeps_the_destination_and_leaves_no_stage() {
    let folder = Scratch::new("sudo-copy-failure");
    let missing_source = folder.join("missing");
    let destination = folder.join("destination");
    fs::write(&destination, b"keep me").expect("write destination");

    let output = run_carry("copy", true, &missing_source, &destination, true);

    assert!(!output.status.success());
    assert_eq!(
        fs::read(&destination).expect("read destination"),
        b"keep me"
    );
    assert!(stages(&folder).is_empty());
}

/// A folder holding an `mv` that acts like coreutils 9.2 to 9.4: with `-n`,
/// skipping an existing destination is an error.
fn mv_failing_on_skip(folder: &Path) -> PathBuf {
    let real = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .map(|folder| folder.join("mv"))
        .find(|candidate| candidate.is_file())
        .expect("mv on PATH");
    let tools = folder.join("tools");
    fs::create_dir(&tools).expect("make tools folder");
    let fake = tools.join("mv");
    fs::write(
        &fake,
        format!(
            "#!/bin/sh\n\"{}\" \"$@\" || exit\nif [ \"$1\" = -n ] && [ -e \"$4\" ]; then\n  echo \"mv: not replacing '$5'\" >&2\n  exit 1\nfi\n",
            real.display()
        ),
    )
    .expect("write fake mv");
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).expect("make fake mv runnable");
    tools
}

#[test]
fn placing_without_replacing_reports_the_destination_when_mv_fails_on_skip() {
    let folder = Scratch::new("sudo-no-clobber-failing-mv");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"new").expect("write source");
    fs::write(&destination, b"existing").expect("write destination");
    let tools = mv_failing_on_skip(&folder);

    let output = run_carry_with("copy", false, &source, &destination, true, Some(&tools));

    assert!(
        output.stderr().contains("mv: not replacing"),
        "the fake mv ran"
    );
    assert!(output.stderr().contains("PHYLE_DESTINATION_EXISTS"));
    assert_eq!(output.status.code(), Some(73));
    assert_eq!(
        fs::read(&destination).expect("read destination"),
        b"existing"
    );
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_failed_rename_without_replacing_keeps_mvs_own_error() {
    // Root ignores folder permissions, so the rename would succeed.
    if unsafe { libc::geteuid() } == 0 {
        return;
    }

    let folder = Scratch::new("sudo-no-clobber-locked-folder");
    let source = folder.join("source");
    let locked = folder.join("locked");
    let destination = locked.join("destination");
    fs::write(&source, b"new").expect("write source");
    fs::create_dir(&locked).expect("make locked folder");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o555)).expect("lock folder");

    let output = run_carry("move", false, &source, &destination, false);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).expect("unlock folder");

    assert!(!output.status.success());
    assert_ne!(output.status.code(), Some(73));
    assert!(!output.stderr().contains("PHYLE_DESTINATION_EXISTS"));
    assert!(source.exists(), "the source stays");
}

#[test]
fn placing_without_replacing_keeps_a_destination_that_appeared_first() {
    let folder = Scratch::new("sudo-no-clobber");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"new").expect("write source");
    fs::write(&destination, b"existing").expect("write destination");

    let output = run_carry("copy", false, &source, &destination, true);

    assert!(!output.status.success());
    assert!(output.stderr().contains("PHYLE_DESTINATION_EXISTS"));
    assert_eq!(output.status.code(), Some(73));
    assert_eq!(
        fs::read(&destination).expect("read destination"),
        b"existing"
    );
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_staged_move_removes_its_source_only_after_placing_it() {
    let folder = Scratch::new("sudo-move");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"new").expect("write source");
    fs::write(&destination, b"old").expect("write destination");

    let output = run_carry("move", true, &source, &destination, true);

    assert!(output.status.success(), "{}", output.stderr());
    assert!(!source.exists());
    assert_eq!(fs::read(&destination).expect("read destination"), b"new");
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_move_that_cannot_be_placed_keeps_both_sides() {
    let folder = Scratch::new("sudo-move-commit-failure");
    let source = folder.join("source");
    let destination = folder.join("destination-directory");
    fs::write(&source, b"source data").expect("write source");
    fs::create_dir(&destination).expect("create conflicting destination");
    fs::write(destination.join("child"), b"existing data").expect("write destination child");

    let output = run_carry("move", true, &source, &destination, true);

    assert!(!output.status.success());
    assert_eq!(fs::read(&source).expect("source remains"), b"source data");
    assert_eq!(
        fs::read(destination.join("child")).expect("destination remains"),
        b"existing data"
    );
    assert!(stages(&folder).is_empty());
}

#[test]
fn the_script_refuses_to_put_a_folder_inside_itself() {
    let folder = Scratch::new("sudo-descendant-target");
    let source = folder.join("source");
    let destination = source.join("nested/copy");
    fs::create_dir(&source).expect("create source folder");
    fs::write(source.join("file.txt"), b"source data").expect("write source file");

    let output = run_carry("copy", false, &source, &destination, true);

    assert!(!output.status.success());
    assert!(output.stderr().contains("PHYLE_INVALID_TRANSFER_TARGET"));
    assert_eq!(output.status.code(), Some(74));
    assert!(!destination.exists());
    assert!(stages(&folder).is_empty());
}

#[test]
fn the_scripts_exit_status_decides_the_error() {
    let call = Call::new("sh").about(Path::new("/from"));
    let to = Path::new("/to/item");

    assert!(carried(&call, exited(0, ""), to).is_ok());

    let inside =
        carried(&call, exited(74, "PHYLE_INVALID_TRANSFER_TARGET\n"), to).expect_err("into itself");
    assert_eq!(inside.kind, ErrorKind::InvalidPath);
    assert_eq!(
        inside.message,
        "A folder cannot be copied or moved into itself or one of its descendants."
    );
    assert_eq!(inside.path.as_deref(), Some("/to/item"));

    let taken = carried(&call, exited(73, "PHYLE_DESTINATION_EXISTS\n"), to).expect_err("taken");
    assert_eq!(taken.kind, ErrorKind::Exists);
    assert_eq!(taken.message, "An item already exists at the destination.");
    assert_eq!(taken.path.as_deref(), Some("/to/item"));

    let other = carried(&call, exited(1, "cp: PHYLE_DESTINATION_EXISTS: denied"), to)
        .expect_err("another failure");
    assert_eq!(other.kind, ErrorKind::SudoFailed);
    assert_eq!(
        other.message,
        "sh failed while running with sudo: cp: PHYLE_DESTINATION_EXISTS: denied"
    );
    assert_eq!(other.path.as_deref(), Some("/from"));
}
