//! The runner and the scripts together, through a stand-in for `sudo` that
//! takes the password `right` and runs the rest as the user.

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

/// A stand-in `sudo` in `folder` that checks the password, then runs the
/// command with `tools`, when given, first on `PATH`.
fn stand_in(folder: &Path, tools: Option<&Path>) -> PathBuf {
    let bin = folder.join("bin");
    fs::create_dir_all(&bin).expect("make bin folder");
    let path = tools.map_or_else(String::new, |tools| {
        format!("PATH='{}':\"$PATH\" ", tools.display())
    });
    let sudo = bin.join("sudo");
    write_runnable(
        &sudo,
        &format!(
            r#"#!/bin/sh
IFS= read -r password || exit 1
if [ "$password" != right ]; then
  echo "Sorry, try again." >&2
  exit 1
fi
shift 4
{path}exec "$@"
"#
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
    let folder = Scratch::new("sudo-runner-copy");
    let source = folder.join("source");
    let destination = folder.join("destination");
    fs::write(&source, b"data").expect("write source");
    let sudo = Sudo::new("right".to_string())
        .through(stand_in(&folder, None))
        .stopped_by(Some(Arc::new(Control::default())));

    sudo.copy(&path(&source), &path(&destination), false)
        .expect("copied");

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
