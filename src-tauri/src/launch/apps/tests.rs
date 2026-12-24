//! Tests for ranking apps.

use super::*;

fn listed(is_system_default: bool, is_remembered_default: bool) -> AppChoice {
    AppChoice {
        id: "app.desktop".to_string(),
        name: "App".to_string(),
        is_system_default,
        is_remembered_default,
    }
}

#[test]
fn apps_rank_remembered_first_then_system_default_then_the_rest() {
    assert_eq!(listed(true, true).rank(), 0);
    assert_eq!(listed(false, true).rank(), 0);
    assert_eq!(listed(true, false).rank(), 1);
    assert_eq!(listed(false, false).rank(), 2);
}

#[test]
fn no_app_for_the_type_is_its_own_error_and_anything_else_a_launch_error() {
    let path = Path::new("/srv/files/data.unknown");
    let none = gio::glib::Error::new(gio::IOErrorEnum::NotSupported, "No application");
    let unreadable = gio::glib::Error::new(gio::IOErrorEnum::NotFound, "No such file");

    let error = not_opened(path, &none);
    assert_eq!(error.kind, ErrorKind::NoDefaultApp);
    assert_eq!(error.path.as_deref(), Some("/srv/files/data.unknown"));
    assert_eq!(not_opened(path, &unreadable).kind, ErrorKind::Launch);
}

fn entry(name: &str, mime: &str) -> DesktopEntry {
    DesktopEntry::parse(
        Path::new(name),
        &format!("[Desktop Entry]\nName={name}\nExec=app %f\nMimeType={mime};"),
    )
    .unwrap()
}

#[test]
fn matroska_alias_recommends_the_player_and_keeps_games_in_other_apps() {
    let choices = AppChoices::ranked(
        FileType::of_name("clip.mkv"),
        vec![
            entry("Game", "application/x-game"),
            entry("Player", "video/x-matroska"),
            entry("Viewer", "*/*"),
        ],
        &HashSet::new(),
        Some("Removed".into()),
        None,
    );
    assert_eq!(choices.apps.len(), 1);
    assert_eq!(choices.apps[0].name, "Player");
    assert_eq!(choices.other_apps.len(), 2);
    assert!(choices.remembered_app_id.is_none());
}

#[test]
fn no_recommendations_does_not_select_an_arbitrary_app() {
    let mut helper = entry("Helper", "text/plain");
    helper.unlisted = true;
    let choices = AppChoices::ranked(
        FileType::of_name("data.unknown"),
        vec![helper, entry("Game", "")],
        &HashSet::new(),
        None,
        Some("Removed".into()),
    );
    assert!(choices.apps.is_empty());
    assert_eq!(choices.other_apps.len(), 1);
    assert_eq!(choices.other_apps[0].id, "Game");
    assert!(choices.system_default_app_id.is_none());
}

#[test]
fn desktop_associations_and_both_defaults_appear_only_once() {
    let choices = AppChoices::ranked(
        FileType::of_name("log.txt"),
        vec![entry("A", ""), entry("B", "text/plain"), entry("C", "")],
        &HashSet::from(["A".into(), "B".into()]),
        Some("C".into()),
        Some("B".into()),
    );
    assert_eq!(
        choices
            .apps
            .iter()
            .map(|app| app.id.as_str())
            .collect::<Vec<_>>(),
        ["C", "B", "A"]
    );
    assert!(choices.other_apps.is_empty());
}
