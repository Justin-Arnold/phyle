//! Batch selection, confirmation and launch boundaries.

use super::*;
use crate::backend::scratch::Scratch;

fn files(count: usize) -> Vec<LocalCopy> {
    (0..count)
        .map(|index| LocalCopy {
            path: PathBuf::from(format!("/tmp/{index}.jpg")),
            remote: RemoteRef::parse(&format!("remote://photos/{index}.jpg")),
        })
        .collect()
}

#[test]
fn selecting_by_name_needs_no_connection_or_archive_extraction() {
    let jpeg = Selection::read(vec![
        "remote://photos/a.JPG".into(),
        "archive:///missing.zip!/b.jpeg".into(),
    ])
    .unwrap();
    assert_eq!(jpeg.format.key, "mime:image/jpeg");
    assert!(Selection::read(vec![
        "remote://photos/a.jpg".into(),
        "remote://photos/b.png".into()
    ])
    .is_err());
    assert!(Selection::read(vec![
        "remote://photos/a.phyleunknown".into(),
        "remote://photos/b.phyleunknown".into()
    ])
    .is_err());
    assert!(Selection::read(vec![]).is_err());
    let mut actual = files(2);
    actual[1].path = PathBuf::from("icons/32x32.png");
    assert!(jpeg.verify_copies(&actual).is_err());
}

#[test]
fn local_selection_rejects_directories_and_nonmatching_types() {
    let dir = Scratch::new("open-batch");
    let paths = ["a.jpg", "b.jpeg", "c.png"].map(|name| {
        let path = dir.join(name);
        std::fs::write(&path, []).unwrap();
        Scratch::text(&path)
    });
    assert!(Selection::read(paths[..2].to_vec()).is_ok());
    assert!(Selection::read(paths.to_vec()).is_err());
    assert!(Selection::read(vec![Scratch::text(&dir)]).is_err());
}

#[test]
fn confirm_ten_separate_launches_and_recheck_the_count_and_app() {
    let mut app = DesktopEntry::parse(
        Path::new("player.desktop"),
        "[Desktop Entry]\nExec=player %f",
    )
    .unwrap();
    assert!(selection::needs_confirmation(&app, 9, None).is_none());
    let approved = selection::needs_confirmation(&app, 10, None).unwrap();
    assert_eq!(approved.count, 10);
    assert!(selection::needs_confirmation(&app, 10, Some(&approved)).is_none());
    assert!(selection::needs_confirmation(&app, 11, Some(&approved)).is_some());
    app.id = "other.desktop".into();
    assert!(selection::needs_confirmation(&app, 10, Some(&approved)).is_some());
    app.exec_line = "player %F".into();
    assert!(selection::needs_confirmation(&app, 50, None).is_none());
}

#[test]
fn a_multi_file_launch_keeps_all_remote_copies_in_sync() {
    let mut calls = vec![];
    let mut watched = vec![];
    selection::dispatch(
        files(50),
        true,
        |paths| {
            calls.push(paths.len());
            Ok(())
        },
        |copy| watched.push(copy.remote.unwrap().inner),
    )
    .unwrap();
    assert_eq!(calls, [50]);
    assert_eq!(watched.len(), 50);
}

#[test]
fn only_successfully_opened_copies_are_watched_after_partial_failure() {
    let mut calls = 0;
    let mut watched = vec![];
    let error = selection::dispatch(
        files(4),
        false,
        |paths| {
            assert_eq!(paths.len(), 1);
            calls += 1;
            if calls == 3 {
                return Err(Error::new(ErrorKind::Launch, "Failed"));
            }
            Ok(())
        },
        |copy| watched.push(copy.path),
    )
    .unwrap_err();
    assert_eq!(calls, 3);
    assert_eq!(
        watched,
        [PathBuf::from("/tmp/0.jpg"), PathBuf::from("/tmp/1.jpg")]
    );
    assert!(error.message.contains("Opened 2 of 4"));
}
