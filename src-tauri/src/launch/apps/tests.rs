//! Tests for ranking apps.

use super::*;

fn listed(is_system_default: bool, is_remembered_default: bool) -> AppChoice {
    AppChoice {
        id: "app.desktop".to_string(),
        name: "App".to_string(),
        description: String::new(),
        desktop_file: "/usr/share/applications/app.desktop".to_string(),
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
