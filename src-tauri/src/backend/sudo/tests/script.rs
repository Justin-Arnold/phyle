use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::runner::exited;
use crate::backend::scratch::Scratch;
use crate::backend::sudo::runner::{Call, Output};
use crate::backend::sudo::script::{carried, CANCELLED, CARRY_SCRIPT, PACK_SCRIPT, WATCHED_RUN};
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

    command
        .arg("-c")
        .arg(CARRY_SCRIPT)
        .arg("phyle-carry-test")
        .arg(action)
        .arg(if overwrite { "1" } else { "0" })
        .arg(source)
        .arg(destination)
        .arg(destination.parent().expect("destination parent"))
        .arg(if always_stage { "1" } else { "0" });

    Held::start(&mut command).finish()
}

/// A script run with its stdin held open, as Phyle runs it: closing stdin
/// cancels it.
pub(super) struct Held {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Held {
    pub(super) fn start(command: &mut Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start the script");
        let stdin = child.stdin.take();
        Self { child, stdin }
    }

    /// Cancels as Phyle does, by closing stdin.
    pub(super) fn cancel(&mut self) {
        drop(self.stdin.take());
    }

    /// Writes `line` to stdin, as sudo leaves the password there when it
    /// had a cached sign-in.
    pub(super) fn say(&mut self, line: &str) {
        let stdin = self.stdin.as_mut().expect("stdin still open");
        stdin.write_all(line.as_bytes()).expect("write the line");
        stdin.write_all(b"\n").expect("end the line");
        stdin.flush().expect("flush the line");
    }

    /// Waits for the script, failing the test after [`SCRIPT_LIMIT`].
    pub(super) fn finish(mut self) -> Output {
        let deadline = Instant::now() + SCRIPT_LIMIT;
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("wait for the script") {
                break status;
            }
            if Instant::now() > deadline {
                let _ = self.child.kill();
                panic!("the script didn't finish");
            }
            thread::sleep(Duration::from_millis(10));
        };
        drop(self.stdin.take());

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        if let Some(mut pipe) = self.child.stdout.take() {
            pipe.read_to_end(&mut stdout).expect("read stdout");
        }
        if let Some(mut pipe) = self.child.stderr.take() {
            pipe.read_to_end(&mut stderr).expect("read stderr");
        }

        Output {
            status,
            stdout,
            stderr,
        }
    }
}

const SCRIPT_LIMIT: Duration = Duration::from_secs(20);

/// Waits until `ready` holds, failing the test after [`SCRIPT_LIMIT`].
pub(super) fn wait_for(what: &str, ready: impl Fn() -> bool) {
    let deadline = Instant::now() + SCRIPT_LIMIT;
    while !ready() {
        assert!(Instant::now() < deadline, "{what} never happened");
        thread::sleep(Duration::from_millis(10));
    }
}

/// Writes `contents` to `path` as a script that can be run. Another
/// process puts it in place, so no fork of this test process, made while
/// another test runs a command, can still hold it open for writing when
/// it's run ("Text file busy").
pub(super) fn write_runnable(path: &Path, contents: &str) {
    let draft = path.with_extension("draft");
    fs::write(&draft, contents).expect("write the script");
    let installed = std::process::Command::new("install")
        .args(["-m", "755"])
        .arg(&draft)
        .arg(path)
        .status()
        .expect("run install");
    assert!(installed.success(), "install the script");
    fs::remove_file(&draft).expect("remove the draft");
}

/// A folder holding `program` as a script that runs `body`, to go first on
/// `PATH`.
pub(super) fn tool(folder: &Path, program: &str, body: &str) -> PathBuf {
    let tools = folder.join("tools");
    fs::create_dir_all(&tools).expect("make tools folder");
    write_runnable(&tools.join(program), &format!("#!/bin/sh\n{body}\n"));
    tools
}

/// A `cp` that makes its destination, then hangs until stopped.
pub(super) fn hanging_cp(folder: &Path) -> PathBuf {
    tool(
        folder,
        "cp",
        r#"for last; do :; done
: > "$last"
exec sleep 60"#,
    )
}

pub(super) fn stages(folder: &Path) -> Vec<PathBuf> {
    fs::read_dir(folder)
        .expect("read test folder")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(".phyle-"))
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
    write_runnable(
        &tools.join("mv"),
        &format!(
            "#!/bin/sh\n\"{}\" \"$@\" || exit\nif [ \"$1\" = -n ] && [ -e \"$4\" ]; then\n  echo \"mv: not replacing '$5'\" >&2\n  exit 1\nfi\n",
            real.display()
        ),
    );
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

    let cancelled =
        carried(&call, exited(CANCELLED, "PHYLE_CANCELLED\n"), to).expect_err("cancelled");
    assert_eq!(cancelled.kind, ErrorKind::Cancelled);
    assert_eq!(cancelled.path.as_deref(), Some("/from"));

    let other = carried(&call, exited(1, "cp: PHYLE_DESTINATION_EXISTS: denied"), to)
        .expect_err("another failure");
    assert_eq!(other.kind, ErrorKind::SudoFailed);
    assert_eq!(
        other.message,
        "sh failed while running with sudo: cp: PHYLE_DESTINATION_EXISTS: denied"
    );
    assert_eq!(other.path.as_deref(), Some("/from"));
}

/// The carry script copying `source` to `destination`, with `tools` first
/// on `PATH`.
fn carry_command(source: &Path, destination: &Path, tools: &Path) -> Command {
    let mut command = Command::new("sh");
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut folders = vec![tools.to_path_buf()];
    folders.extend(std::env::split_paths(&path));
    command
        .env("PATH", std::env::join_paths(folders).expect("join PATH"))
        .arg("-c")
        .arg(CARRY_SCRIPT)
        .arg("phyle-carry-test")
        .args(["copy", "0"])
        .arg(source)
        .arg(destination)
        .arg(destination.parent().expect("destination parent"))
        .arg("1");
    command
}

#[test]
fn a_cancel_stops_the_copy_and_leaves_no_stage() {
    let folder = Scratch::new("sudo-cancel-line");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"data").expect("write source");
    let tools = hanging_cp(&folder);

    let mut run = Held::start(&mut carry_command(&source, &destination, &tools));
    wait_for("the copy starting", || !stages(&folder).is_empty());
    run.cancel();
    let output = run.finish();

    assert_eq!(output.status.code(), Some(CANCELLED), "{}", output.stderr());
    assert!(output.stderr().contains("PHYLE_CANCELLED"));
    assert!(stages(&folder).is_empty());
    assert!(!destination.exists());
    assert_eq!(fs::read(&source).expect("source remains"), b"data");
}

#[test]
fn a_jobs_item_is_staged_under_its_own_prefix_and_removed_when_phyle_goes() {
    let folder = Scratch::new("sudo-stage-prefix");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"data").expect("write source");
    let tools = hanging_cp(&folder);
    let prefix = crate::copier::stage_prefix("copy-18c-2", 3);

    let mut command = carry_command(&source, &destination, &tools);
    command.arg(&prefix);
    let mut run = Held::start(&mut command);
    wait_for("the copy starting", || !stages(&folder).is_empty());
    let staged = stages(&folder);
    let name = staged[0]
        .file_name()
        .expect("a name")
        .to_string_lossy()
        .into_owned();
    assert!(name.starts_with(".phyle-copy-18c-2-3."), "{name}");
    run.cancel();
    let output = run.finish();

    assert_eq!(output.status.code(), Some(CANCELLED), "{}", output.stderr());
    assert!(stages(&folder).is_empty());
    assert!(!destination.exists());
}

#[test]
fn a_line_on_stdin_such_as_an_unread_password_doesnt_cancel_the_copy() {
    let folder = Scratch::new("sudo-cancel-line");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"data").expect("write source");
    let started = folder.join("started");
    let go = folder.join("go");
    // A `cp` that writes the data once told to go on.
    let tools = tool(
        &folder,
        "cp",
        &format!(
            "for last; do :; done; : > '{}'; while [ ! -e '{}' ]; do sleep 0.01; done; printf data > \"$last\"",
            started.display(),
            go.display()
        ),
    );

    let mut run = Held::start(&mut carry_command(&source, &destination, &tools));
    wait_for("the copy starting", || started.exists());
    run.say("right");
    thread::sleep(Duration::from_millis(200));
    fs::write(&go, b"").expect("let the copy go on");
    let output = run.finish();

    assert!(output.status.success(), "{}", output.stderr());
    assert_eq!(fs::read(&destination).expect("placed"), b"data");
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_cancel_after_the_copy_lets_the_script_finish() {
    let folder = Scratch::new("sudo-cancel-late");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"data").expect("write source");
    // A `sync`, run right after the copy, that waits for the cancel.
    let syncing = folder.join("syncing");
    let tools = tool(
        &folder,
        "sync",
        &format!(
            ": > '{}'; while [ ! -e '{}' ]; do sleep 0.01; done",
            syncing.display(),
            folder.join("cancelled").display()
        ),
    );

    let mut run = Held::start(&mut carry_command(&source, &destination, &tools));
    wait_for("the copy finishing", || syncing.exists());
    run.cancel();
    fs::write(folder.join("cancelled"), b"").expect("let sync go on");
    let output = run.finish();

    assert!(output.status.success(), "{}", output.stderr());
    assert_eq!(fs::read(&destination).expect("placed"), b"data");
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_watched_run_passes_the_commands_status_and_output_through() {
    let mut command = Command::new("sh");
    command
        .args(["-c", WATCHED_RUN, "phyle-run", "sh", "-c"])
        .arg("echo out; echo err >&2; exit 3");

    let output = Held::start(&mut command).finish();

    assert_eq!(output.status.code(), Some(3));
    assert_eq!(output.stdout, b"out\n");
    assert_eq!(output.stderr(), "err\n");
}

#[test]
fn a_cancelled_watched_run_stops_its_command() {
    let folder = Scratch::new("sudo-watched-cancel");
    let started = folder.join("started");
    let mut command = Command::new("sh");
    command
        .args(["-c", WATCHED_RUN, "phyle-run", "sh", "-c"])
        .arg(format!(": > '{}'; exec sleep 60", started.display()));

    let mut run = Held::start(&mut command);
    wait_for("the command starting", || started.exists());
    let began = Instant::now();
    run.cancel();
    let output = run.finish();

    assert_eq!(output.status.code(), Some(CANCELLED));
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "stopped promptly"
    );
}

/// The pack script writing `content` with a stand-in tool to `destination`.
fn pack_command(destination: &Path, replace: bool, stage: &Path, tool_body: &str) -> Command {
    let mut command = Command::new("sh");
    command
        .args(["-c", PACK_SCRIPT, "phyle-pack-test"])
        .arg(destination)
        .arg(if replace { "1" } else { "0" })
        .arg(stage)
        .args(["--", "sh", "-c", tool_body, "fake-tool"])
        .arg(stage);
    command
}

#[test]
fn a_packed_archive_replaces_the_destination_only_once_written() {
    let folder = Scratch::new("sudo-pack-replace");
    let destination = folder.join("archive.tar");
    let stage = folder.join(".phyle-pack-1-archive.tar");
    fs::write(&destination, b"old").expect("write old archive");

    let output = Held::start(&mut pack_command(
        &destination,
        true,
        &stage,
        r#"printf new > "$1""#,
    ))
    .finish();

    assert!(output.status.success(), "{}", output.stderr());
    assert_eq!(fs::read(&destination).expect("read archive"), b"new");
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_packed_archive_never_replaces_what_appeared_without_overwrite() {
    let folder = Scratch::new("sudo-pack-taken");
    let destination = folder.join("archive.tar");
    let stage = folder.join(".phyle-pack-1-archive.tar");
    let body = format!(
        r#"printf new > "$1"; printf first > '{}'"#,
        destination.display()
    );

    let output = Held::start(&mut pack_command(&destination, false, &stage, &body)).finish();

    assert_eq!(output.status.code(), Some(73), "{}", output.stderr());
    assert_eq!(fs::read(&destination).expect("read archive"), b"first");
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_cancelled_or_failed_pack_leaves_the_destination_as_it_was() {
    let folder = Scratch::new("sudo-pack-cancel");
    let destination = folder.join("archive.tar");
    let stage = folder.join(".phyle-pack-1-archive.tar");
    fs::write(&destination, b"old").expect("write old archive");

    let mut run = Held::start(&mut pack_command(
        &destination,
        true,
        &stage,
        r#"printf partial > "$1"; exec sleep 60"#,
    ));
    wait_for("the archive starting", || stage.exists());
    run.cancel();
    let cancelled = run.finish();

    let failed = Held::start(&mut pack_command(
        &destination,
        true,
        &stage,
        r#"printf partial > "$1"; exit 2"#,
    ))
    .finish();

    assert_eq!(cancelled.status.code(), Some(CANCELLED));
    assert_eq!(failed.status.code(), Some(2));
    assert_eq!(fs::read(&destination).expect("read archive"), b"old");
    assert!(stages(&folder).is_empty());
}
