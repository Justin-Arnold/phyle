use super::*;
use crate::model::EntryKind;

fn entry(name: &str, kind: EntryKind) -> Entry {
    Entry {
        name: name.to_string(),
        path: format!("/{name}"),
        kind,
        size: None,
        modified_at: None,
        is_hidden: false,
        is_symlink: false,
        is_readonly: false,
        tag_color: None,
        error: None,
    }
}

#[test]
fn entries_sort_by_kind_then_name_ignoring_case_then_exact_name() {
    let mut entries = vec![
        entry("zeta", EntryKind::Other),
        entry("b", EntryKind::File),
        entry("link", EntryKind::Symlink),
        entry("B", EntryKind::File),
        entry("a", EntryKind::File),
        entry("Zoo", EntryKind::Directory),
        entry("apple", EntryKind::Directory),
    ];

    sort_listing(&mut entries);

    let names = entries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, vec!["apple", "Zoo", "a", "B", "b", "link", "zeta"]);
}
