//! The runner and the scripts together, through a stand-in for `sudo` that
//! takes the password `right` and runs the rest as the user. Like sudo run
//! without a terminal, it keeps the sign-in once given, then reads no
//! password unless given `-k`, and after a wrong one it reads stdin again.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;

use super::script::{hanging_cp, stages, wait_for, write_runnable};
use crate::archive::{PackFormat, PackOptions};
use crate::backend::scratch::Scratch;
use crate::backend::sudo::Sudo;
use crate::error::ErrorKind;
use crate::jobs::Control;

/// A stand-in `sudo` in `folder` that checks the password unless it holds
/// a sign-in, then runs the command with `tools`, when given, first on
/// `PATH`. `-v` only checks. `-k` ignores the sign-in and keeps none.
fn stand_in(folder: &Path, tools: Option<&Path>) -> PathBuf {
    let bin = folder.join("bin");
    fs::create_dir_all(&bin).expect("make bin folder");
    let path = tools.map_or_else(String::new, |tools| {
        format!("PATH='{}':\"$PATH\" ", tools.display())
    });
    let signed_in = bin.join("signed-in");
    let sudo = bin.join("sudo");
    write_runnable(
        &sudo,
        &format!(
            r#"#!/bin/sh
[ "$LC_ALL" = C ] || exit 3
validate=0
fresh=0
while [ $# -gt 0 ]; do
  case "$1" in
    --) shift; break ;;
    -v) validate=1; shift ;;
    -k) fresh=1; shift ;;
    -p) shift 2 ;;
    *) shift ;;
  esac
done
if [ "$fresh" = 1 ] || [ ! -e '{signed_in}' ]; then
  tries=0
  while :; do
    IFS= read -r password || {{ echo "sudo: no password was provided" >&2; exit 1; }}
    [ "$password" = right ] && break
    echo "Sorry, try again." >&2
    tries=$((tries + 1))
    if [ "$tries" -ge 3 ]; then
      echo "sudo: 3 incorrect password attempts" >&2
      exit 1
    fi
  done
  [ "$fresh" = 1 ] || : > '{signed_in}'
fi
[ "$validate" = 1 ] && exit 0
{path}exec "$@"
"#,
            signed_in = signed_in.display()
        ),
    );
    sudo
}

fn path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[test]
fn cancelling_the_job_stops_a_copy_as_root_and_leaves_no_stage() {
    let folder = Scratch::new("sudo-runner-cancel");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"data").expect("write source");
    let tools = hanging_cp(&folder);
    let control = Arc::new(Control::default());
    let sudo = Sudo::new("right".to_string())
        .through(stand_in(&folder, Some(&tools)))
        .stopped_by(Some(control.clone()));

    let copy = {
        let (source, destination) = (path(&source), path(&destination));
        thread::spawn(move || sudo.copy(&source, &destination, false))
    };
    wait_for("the copy starting", || !stages(&folder).is_empty());
    control.cancel();
    let error = copy
        .join()
        .expect("the copy thread ends")
        .expect_err("the copy was cancelled");

    assert_eq!(error.kind, ErrorKind::Cancelled);
    assert_eq!(error.path, Some(path(&source)));
    assert!(stages(&folder).is_empty());
    assert!(!destination.exists());
}

#[test]
fn a_copy_as_root_that_is_not_cancelled_finishes() {
    let parent_locale = std::env::var_os("LC_ALL");
    let folder = Scratch::new("sudo-runner-copy");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"data").expect("write source");
    let sudo = Sudo::new("right".to_string())
        .through(stand_in(&folder, None))
        .stopped_by(Some(Arc::new(Control::default())));

    sudo.copy(&path(&source), &path(&destination), false)
        .expect("copied");

    assert_eq!(std::env::var_os("LC_ALL"), parent_locale);
    assert_eq!(fs::read(&destination).expect("read copy"), b"data");
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_delete_as_root_runs_through_the_watched_command() {
    let folder = Scratch::new("sudo-runner-delete");
    let doomed = folder.join("doomed");
    fs::create_dir_all(doomed.join("inner")).expect("make folder");
    fs::write(doomed.join("inner/file"), b"x").expect("write file");
    let sudo = Sudo::new("right".to_string()).through(stand_in(&folder, None));

    sudo.delete(&path(&doomed)).expect("deleted");

    assert!(!doomed.exists());
}

#[test]
fn copies_as_root_again_and_again() {
    let folder = Scratch::new("sudo-runner-again");
    let sudo = Sudo::new("right".to_string())
        .through(stand_in(&folder, None))
        .stopped_by(Some(Arc::new(Control::default())));

    for name in ["first", "second", "third"] {
        let source = folder.join(name);
        fs::write(&source, name).expect("write source");
        let destination = folder.join(format!("{name}-copy"));

        sudo.copy(&path(&source), &path(&destination), false)
            .unwrap_or_else(|error| panic!("{name} copied: {error:?}"));

        assert_eq!(fs::read(&destination).expect("read copy"), name.as_bytes());
    }
}

// sudo kept the sign-in from a right password, so a wrong one worked for
// minutes after.
#[test]
fn a_wrong_password_after_a_right_one_is_rejected() {
    let folder = Scratch::new("sudo-runner-wrong-after-right");
    let program = stand_in(&folder, None);
    let right = Sudo::new("right".to_string())
        .through(program.clone())
        .stopped_by(Some(Arc::new(Control::default())));
    let wrong = Sudo::new("wrong".to_string())
        .through(program)
        .stopped_by(Some(Arc::new(Control::default())));
    let first = folder.join("first");
    let second = folder.join("second");
    let listed = folder.join("listed");
    fs::write(&first, b"1").expect("write first");
    fs::write(&second, b"2").expect("write second");
    fs::create_dir(&listed).expect("make folder");

    right
        .copy(&path(&first), &path(&folder.join("first-copy")), false)
        .expect("copied with the right password");
    // Hold a sign-in however the right one went, as sudo would.
    fs::write(folder.join("bin/signed-in"), b"").expect("sign in");

    let copy = wrong
        .copy(&path(&second), &path(&folder.join("second-copy")), false)
        .expect_err("a copy with the wrong password");
    let moved = wrong
        .move_to(&path(&second), &path(&folder.join("second-moved")), false)
        .expect_err("a move with the wrong password");
    let list = wrong
        .list(&path(&listed))
        .expect_err("a listing with the wrong password");

    assert_eq!(copy.kind, ErrorKind::SudoRejected);
    assert_eq!(moved.kind, ErrorKind::SudoRejected);
    assert_eq!(list.kind, ErrorKind::SudoRejected);
    assert!(!folder.join("second-copy").exists());
    assert!(second.exists());
}

#[test]
fn a_wrong_password_for_a_watched_run_fails_at_once() {
    let folder = Scratch::new("sudo-runner-wrong-watched");
    let doomed = folder.join("doomed");
    fs::write(&doomed, b"x").expect("write file");
    let sudo = Sudo::new("wrong".to_string())
        .through(stand_in(&folder, None))
        .stopped_by(Some(Arc::new(Control::default())));

    // A delete goes straight to a watched run, whose stdin stays open.
    let delete = {
        let doomed = path(&doomed);
        thread::spawn(move || sudo.delete(&doomed))
    };
    wait_for("the delete failing", || delete.is_finished());
    let error = delete
        .join()
        .expect("the delete thread ends")
        .expect_err("rejected");

    assert_eq!(error.kind, ErrorKind::SudoRejected);
    assert!(doomed.exists());
}

#[test]
fn a_test_that_cannot_run_is_an_error_not_a_no() {
    let folder = Scratch::new("sudo-runner-test");
    let tools = folder.join("tools");
    fs::create_dir_all(&tools).expect("make tools folder");
    write_runnable(
        &tools.join("test"),
        "#!/bin/sh\necho 'test: too many arguments' >&2\nexit 2\n",
    );
    let broken =
        Sudo::new("right".to_string()).through(stand_in(&folder.join("broken"), Some(&tools)));
    let plain = Sudo::new("right".to_string()).through(stand_in(&folder.join("plain"), None));
    let missing = folder.join("missing");

    assert!(!plain.is_folder(&missing).expect("test says no"));
    assert!(plain.is_folder(&folder).expect("test says yes"));
    let error = broken
        .is_folder(&missing)
        .expect_err("a test that failed to run");
    assert_eq!(error.kind, ErrorKind::SudoFailed);
}

#[test]
fn a_wrong_password_is_rejected_before_a_watched_script_runs() {
    let folder = Scratch::new("sudo-runner-rejected");
    let doomed = folder.join("doomed");
    fs::write(&doomed, b"x").expect("write file");
    let sudo = Sudo::new("wrong".to_string()).through(stand_in(&folder, None));

    let error = sudo.delete(&path(&doomed)).expect_err("rejected");

    assert_eq!(error.kind, ErrorKind::SudoRejected);
    assert!(doomed.exists());
}

#[test]
fn an_archive_packed_as_root_replaces_the_old_one_only_when_written() {
    let folder = Scratch::new("sudo-runner-pack");
    let items = folder.join("items");
    fs::create_dir(&items).expect("make items folder");
    fs::write(items.join("a.txt"), b"a").expect("write item");
    let destination = folder.join("out.tar");
    fs::write(&destination, b"old").expect("write old archive");
    let sudo = Sudo::new("right".to_string()).through(stand_in(&folder, None));
    let options = PackOptions {
        format: PackFormat::Tar,
        ..PackOptions::default()
    };

    sudo.pack(
        &[path(&items.join("a.txt"))],
        &path(&destination),
        true,
        &options,
    )
    .expect("packed");

    let archive = fs::read(&destination).expect("read archive");
    assert_ne!(archive, b"old");
    assert!(archive.windows(5).any(|window| window == b"a.txt"));
    assert!(stages(&folder).is_empty());
}

#[test]
fn a_recursive_chmod_as_root_follows_the_x_rule_like_the_local_one() {
    use std::os::unix::fs::PermissionsExt;

    let folder = Scratch::new("sudo-chmod-x");
    let shared = folder.join("shared");
    let sub = shared.join("sub");
    fs::create_dir_all(&sub).expect("nested folders");
    let plain = shared.join("notes.txt");
    let tool = sub.join("tool.sh");
    fs::write(&plain, "x").expect("write plain");
    fs::write(&tool, "y").expect("write tool");
    let set = |path: &Path, mode: u32| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).expect("set mode");
    };
    let mode = |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o7777;
    set(&plain, 0o600);
    set(&tool, 0o700);
    let sudo = Sudo::new("right".to_string()).through(stand_in(&folder, None));
    let setgid = if folder.takes_setgid() { 0o2000 } else { 0 };

    sudo.chmod(&path(&shared), 0o775 | setgid, true)
        .expect("recursive chmod");
    assert_eq!(mode(&shared), 0o775 | setgid);
    assert_eq!(mode(&sub), 0o775 | setgid);
    assert_eq!(mode(&plain), 0o664);
    assert_eq!(mode(&tool), 0o775);

    // A mode without setgid takes it off a folder again.
    sudo.chmod(&path(&shared), 0o755, false)
        .expect("plain chmod");
    assert_eq!(mode(&shared), 0o755);
}

#[test]
fn manual_creation_as_root_never_replaces_an_item() {
    let folder = Scratch::new("sudo-new-item");
    let sudo = Sudo::new("right".to_string()).through(stand_in(&folder, None));
    let file = folder.join("new file");
    sudo.create_file(&path(&file)).unwrap();
    fs::write(&file, b"original").unwrap();
    let sub = folder.join("sub");
    sudo.create_folder(&path(&sub)).unwrap();
    let link = folder.join("dangling");
    std::os::unix::fs::symlink("missing", &link).unwrap();
    for item in [&file, &sub, &link] {
        assert_eq!(
            sudo.create_file(&path(item)).unwrap_err().kind,
            ErrorKind::Exists
        );
        assert_eq!(
            sudo.create_folder(&path(item)).unwrap_err().kind,
            ErrorKind::Exists
        );
    }
    assert_eq!(fs::read(file).unwrap(), b"original");
    assert!(!folder.join("missing").exists());
}
