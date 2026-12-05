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
