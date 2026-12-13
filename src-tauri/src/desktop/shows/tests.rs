use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use super::{path_of, Show, Shows};

fn show(folder: &str, item: Option<&str>) -> Show {
    Show {
        folder: folder.into(),
        item: item.map(Into::into),
    }
}

#[test]
fn paths_come_from_arguments_and_file_uris() {
    let cwd = Path::new("/home/someone/code");
    let of = |arg: &str| path_of(OsStr::new(arg), cwd);

    assert_eq!(of("/srv/media"), Some(PathBuf::from("/srv/media")));
    assert_eq!(of("notes"), Some(PathBuf::from("/home/someone/code/notes")));
    assert_eq!(
        of("file:///home/someone/My%20Films/a%23b.mkv"),
        Some(PathBuf::from("/home/someone/My Films/a#b.mkv"))
    );
    assert_eq!(of("FILE:///tmp"), Some(PathBuf::from("/tmp")));
    assert_eq!(of("sftp://agents/home"), None);
    assert_eq!(of("--new-window"), None);
    assert_eq!(of(""), None);
}

#[test]
fn a_folder_is_shown_itself_and_anything_else_in_its_folder() {
    let root = std::env::temp_dir().join(format!("phyle-shows-{}", crate::paths::nonce(10)));
    let folder = root.join("films");
    std::fs::create_dir_all(&folder).expect("a folder");
    let file = folder.join("film.mkv");
    std::fs::write(&file, b"").expect("a file");
    let text = |path: &Path| path.to_str().expect("a UTF-8 path").to_string();

    assert_eq!(Show::given(&folder), Some(show(&text(&folder), None)));
    assert_eq!(
        Show::given(&file),
        Some(show(&text(&folder), Some(&text(&file))))
    );
    assert_eq!(Show::given(&folder.join("missing")), None);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_item_is_shown_in_its_folder_and_the_root_itself() {
    assert_eq!(
        Show::item(Path::new("/srv/media/films")),
        Some(show("/srv/media", Some("/srv/media/films")))
    );
    assert_eq!(Show::item(Path::new("/")), Some(show("/", None)));
    assert_eq!(
        Show::folder(Path::new("/srv/media")),
        Some(show("/srv/media", None))
    );
}

#[test]
fn shows_wait_until_taken_once() {
    let shows = Shows::default();
    shows.add([show("/a", None)]);
    shows.add([show("/b", Some("/b/c"))]);

    assert_eq!(shows.take(), [show("/a", None), show("/b", Some("/b/c"))]);
    assert!(shows.take().is_empty());
}
