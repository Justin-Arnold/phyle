//! Tests for reading desktop entries.

use super::*;

mod exec;

const EDITOR_DESKTOP_FILE: &str = "/usr/share/applications/org.example.Editor.desktop";

fn parse(text: &str) -> Option<DesktopEntry> {
    DesktopEntry::parse(Path::new(EDITOR_DESKTOP_FILE), text)
}

fn strings(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

fn with_mime_types(mime_types: &[&str]) -> DesktopEntry {
    DesktopEntry {
        id: "app.desktop".to_string(),
        name: "App".to_string(),
        icon: None,
        exec_line: "app %f".to_string(),
        file: PathBuf::from("/usr/share/applications/app.desktop"),
        opens: strings(mime_types),
        unlisted: false,
    }
}

#[test]
fn a_desktop_entry_yields_its_id_name_exec_and_mime_types() {
    let entry = parse(
        "[Desktop Entry]\nType=Application\nName=Example Editor\nExec=example-editor --new %F\nMimeType=text/plain;text/markdown;\n",
    )
    .expect("desktop entry");

    assert_eq!(entry.id, "org.example.Editor.desktop");
    assert_eq!(entry.name, "Example Editor");
    assert_eq!(entry.exec_line, "example-editor --new %F");
    assert_eq!(entry.file, PathBuf::from(EDITOR_DESKTOP_FILE));
    assert_eq!(entry.opens, strings(&["text/plain", "text/markdown"]));
    assert!(!entry.unlisted);
}

#[test]
fn a_desktop_entry_without_a_type_counts_as_an_application() {
    let entry = parse("[Desktop Entry]\nName=Editor\nExec=editor\n").expect("desktop entry");

    assert_eq!(entry.name, "Editor");
    assert!(entry.opens.is_empty());
}

#[test]
fn desktop_entries_that_are_not_applications_are_skipped() {
    assert!(parse("[Desktop Entry]\nType=Link\nName=Site\nExec=site\n").is_none());
    assert!(parse("[Desktop Entry]\nType=application\nName=Editor\nExec=editor\n").is_none());
}

#[test]
fn hidden_desktop_entries_are_skipped_but_no_display_ones_are_kept_and_marked() {
    assert!(parse("[Desktop Entry]\nName=Editor\nExec=editor\nHidden=TRUE\n").is_none());
    assert!(parse("[Desktop Entry]\nName=Editor\nExec=editor\nHidden=false\n").is_some());

    let entry = parse("[Desktop Entry]\nName=Editor\nExec=editor\nNoDisplay=True\n")
        .expect("desktop entry");
    assert!(entry.unlisted);
    let shown =
        parse("[Desktop Entry]\nName=Editor\nExec=editor\nNoDisplay=yes\n").expect("desktop entry");
    assert!(!shown.unlisted);
}

#[test]
fn desktop_entries_without_an_exec_line_are_skipped() {
    assert!(parse("[Desktop Entry]\nName=Editor\n").is_none());
    assert!(parse("[Desktop Entry]\nName=Editor\nExec=   \n").is_none());
}

#[test]
fn a_desktop_entry_without_a_name_is_named_after_its_file() {
    assert_eq!(
        parse("[Desktop Entry]\nExec=editor\n")
            .expect("desktop entry")
            .name,
        "org.example.Editor"
    );
    assert_eq!(
        parse("[Desktop Entry]\nName=  \nExec=editor\n")
            .expect("desktop entry")
            .name,
        "org.example.Editor"
    );
}

#[test]
fn localized_desktop_keys_are_ignored() {
    let entry =
        parse("[Desktop Entry]\nName[de]=Beispiel\nName=Example\nName[fr]=Exemple\nExec=editor\n")
            .expect("desktop entry");

    assert_eq!(entry.name, "Example");
}

#[test]
fn only_keys_inside_the_desktop_entry_group_are_read() {
    let entry = parse(
        "Name=Outside\nExec=outside\n[Desktop Entry]\nName=Inside\nExec=inside %f\n[Desktop Action new-window]\nName=Action\nExec=action %f\n",
    )
    .expect("desktop entry");

    assert_eq!(entry.name, "Inside");
    assert_eq!(entry.exec_line, "inside %f");
    assert!(parse("[Desktop Action new-window]\nName=Action\nExec=action\n").is_none());
}

#[test]
fn a_repeated_desktop_key_keeps_the_last_value() {
    let entry =
        parse("[Desktop Entry]\nName=First\nExec=first\nName=Second\n").expect("desktop entry");

    assert_eq!(entry.name, "Second");
}

#[test]
fn desktop_comments_blank_lines_and_surrounding_spaces_are_ignored() {
    let entry = parse(
        "# comment\n\n   [Desktop Entry]   \n  # another\n   Name=Spaced Out   \n\tExec=editor   %f  \n",
    )
    .expect("desktop entry");

    assert_eq!(entry.name, "Spaced Out");
    assert_eq!(entry.exec_line, "editor   %f");
}

#[test]
fn desktop_keys_with_spaces_around_the_equals_sign_are_read() {
    assert_eq!(
        parse("[Desktop Entry]\nName = Spaced\nExec=editor\n")
            .expect("desktop entry")
            .name,
        "Spaced"
    );
    assert_eq!(
        parse("[Desktop Entry]\nName=Editor\nExec = editor %f\n")
            .expect("a spaced Exec")
            .exec_line,
        "editor %f"
    );
}

#[test]
fn desktop_values_keep_any_further_equals_signs() {
    let entry =
        parse("[Desktop Entry]\nName=Editor\nExec=env FOO=bar editor %f\n").expect("desktop entry");

    assert_eq!(entry.exec_line, "env FOO=bar editor %f");
}

#[test]
fn desktop_mime_types_are_trimmed_and_empty_entries_dropped() {
    let entry =
        parse("[Desktop Entry]\nName=Editor\nExec=editor\nMimeType= text/plain ; image/png ;;\n")
            .expect("desktop entry");

    assert_eq!(entry.opens, strings(&["text/plain", "image/png"]));
}

#[test]
fn parsing_a_desktop_file_reads_it_from_disk() {
    let root = std::env::temp_dir().join(format!(
        "phyle-open-with-{}-{}",
        std::process::id(),
        crate::paths::nonce(10)
    ));
    std::fs::create_dir_all(&root).expect("create temp root");
    let file = root.join("viewer.desktop");
    std::fs::write(&file, "[Desktop Entry]\nExec=viewer %u\n").expect("write desktop file");

    let entry = DesktopEntry::read(&file).expect("desktop file");
    assert_eq!(entry.id, "viewer.desktop");
    assert_eq!(entry.name, "viewer");
    assert_eq!(entry.file, file);
    assert!(DesktopEntry::read(&root.join("missing.desktop")).is_none());

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn matches_equivalent_types_but_not_wildcards() {
    assert!(with_mime_types(&["text/plain"]).handles("text/plain"));
    assert!(with_mime_types(&["video/x-matroska"]).handles("video/matroska"));
    assert!(!with_mime_types(&["*/*"]).handles("image/png"));
    assert!(!with_mime_types(&["text/*"]).handles("text/plain"));
    assert!(!with_mime_types(&["Text/Plain"]).handles("text/plain"));
    assert!(!with_mime_types(&[]).handles("text/plain"));
}

#[test]
fn resolves_icons_from_desktop_entries_only() {
    for icon in ["video-player", "/opt/Player/icon.png"] {
        let entry = parse(&format!("[Desktop Entry]\nExec=app %U\nIcon={icon}\n")).unwrap();
        assert_eq!(entry.icon.as_deref(), Some(icon));
    }
    assert!(DesktopEntry::by_id("../fake.desktop").is_none());
    assert!(DesktopEntry::by_id("/tmp/fake.desktop").is_none());
    assert!(DesktopEntry::by_id("icon.png").is_none());
}

#[test]
fn file_identity_for_a_desktop_file_in_a_subfolder() {
    use crate::backend::scratch::Scratch;
    use std::fs;

    let root = Scratch::new("desktop-identity");
    let dirs = [root.join("user"), root.join("system")];
    let nested = dirs[0].join("vendor/tools/Editor.desktop");
    let id = "vendor-tools-Editor.desktop";
    let editor = "[Desktop Entry]\nName=Editor\nExec=edit %k %f\n";
    fs::create_dir_all(nested.parent().unwrap()).unwrap();
    fs::create_dir(&dirs[1]).unwrap();
    fs::write(&nested, editor).unwrap();
    fs::write(dirs[1].join(id), editor).unwrap();
    std::os::unix::fs::symlink(&dirs[0], dirs[0].join("vendor/loop")).unwrap();

    let installed = DesktopEntry::installed_in(&dirs);
    assert_eq!(installed.len(), 1);
    assert_eq!(installed[0].id, id);
    assert_eq!(installed[0].file, nested);
    let found = DesktopEntry::by_id_in(&dirs, id).unwrap();
    assert_eq!(found.id, id);
    assert_eq!(found.file, nested);
    assert!(DesktopEntry::by_id_in(&dirs, "vendor/tools/Editor.desktop").is_none());

    fs::write(dirs[0].join(id), "[Desktop Entry]\nHidden=true\n").unwrap();
    assert!(DesktopEntry::installed_in(&dirs).is_empty());
    assert!(DesktopEntry::by_id_in(&dirs, id).is_none());
}
