//! Inventory desktop launches separately from the supported package actions.
//! Never execute a desktop entry, infer use from file access, or treat two
//! installations of the same desktop ID as one installation.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, ErrorKind, Result};
use crate::launch::desktop_entry::DesktopEntry;
use quick_xml::{events::Event, Reader};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Serialize, specta::Type)]
pub struct Installation {
    pub id: String,
    pub name: String,
    pub source: String,
    pub path: String,
    pub package: Option<String>,
    pub requested: Option<String>,
    pub seen: Option<String>,
    pub shared: bool,
    pub stamp: String,
    pub data: Vec<String>,
    #[serde(skip)]
    #[specta(skip)]
    remove: Option<Removal>,
}

#[derive(Serialize, specta::Type)]
pub struct AppInventory {
    pub apps: Vec<Installation>,
    pub runtimes: Vec<String>,
    pub languages: Option<String>,
    pub flatpak: Option<String>,
}

#[derive(Debug)]
enum Removal {
    Profile(PathBuf, String),
    Flatpak(String),
}

fn invalid(reason: &str) -> Error {
    Error::new(ErrorKind::InvalidInput, reason)
}
fn check() -> Result<()> {
    if !crate::identity::DISK {
        return Err(invalid("Open Phyle Disk first."));
    }
    Ok(())
}

pub(super) fn location(var: &str, home: &Path, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(fallback))
}

fn valid_key(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-+".contains(&b))
}

fn profile_package(manifest: &serde_json::Value, file: &Path) -> Option<String> {
    let mut matches = manifest
        .get("elements")?
        .as_object()?
        .iter()
        .filter(|(_, e)| {
            e["active"] == true
                && e["storePaths"].as_array().is_some_and(|paths| {
                    paths.iter().filter_map(|p| p.as_str()).any(|p| {
                        Path::new(p).parent() == Some(Path::new("/nix/store"))
                            && file.starts_with(p)
                    })
                })
        });
    let (name, _) = matches.next()?;
    (valid_key(name) && matches.next().is_none()).then(|| name.clone())
}

// Read only app identifiers and dates. Document URLs, titles and command
// lines from the user's recent-file list never enter an app record.
fn requests(xml: &[u8]) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    let mut reader = Reader::from_reader(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Eof) | Err(_) => break,
            Ok(Event::Empty(tag) | Event::Start(tag))
                if tag.local_name().as_ref() == b"application" =>
            {
                let mut name = None;
                let mut date = None;
                for a in tag.attributes().flatten() {
                    let Ok(s) = a.unescape_value() else { continue };
                    match a.key.as_ref() {
                        b"name" => name = Some(s.into_owned()),
                        b"modified" => {
                            date = gtk::glib::DateTime::from_iso8601(&s, None)
                                .ok()
                                .and_then(|d| d.to_utc().ok()?.format("%F").ok())
                                .map(|d| d.to_string())
                        }
                        _ => (),
                    }
                }
                if let (Some(key), Some(value)) = (name, date) {
                    let last = result.entry(key).or_insert_with(String::new);
                    if value > *last {
                        *last = value;
                    }
                }
            }
            _ => (),
        }
    }
    result
}

fn flatpak(args: &[&str]) -> Result<String> {
    check()?;
    let bin = ["/run/current-system/sw/bin/flatpak", "/usr/bin/flatpak"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .ok_or_else(|| invalid("Flatpak is unavailable."))?;
    let out = Command::new(bin)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| Error::io("Start Flatpak", Path::new(bin), e))?;
    if !out.status.success() {
        return Err(invalid(
            String::from_utf8_lossy(&out.stderr)
                .lines()
                .last()
                .unwrap_or("Flatpak could not finish."),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
}

fn refs() -> Result<String> {
    let mut lines = Vec::new();
    for (kind, flag) in [("app", "--app"), ("runtime", "--runtime")] {
        let values = flatpak(&[
            "list",
            "--user",
            flag,
            "--all",
            "--columns=ref:full,active:full",
        ])?;
        for line in values.lines() {
            let prefix = format!("{kind}/");
            lines.push(format!(
                "{prefix}{}",
                line.strip_prefix(&prefix).unwrap_or(line)
            ));
        }
    }
    lines.sort();
    Ok(lines.join("\n"))
}

fn flatpak_id(reference: &str) -> Option<&str> {
    let mut parts = reference.split('/');
    if parts.next()? != "app" {
        return None;
    }
    let id = parts.next()?;
    let arch = parts.next()?;
    let branch = parts.next()?;
    (valid_key(id)
        && !arch.is_empty()
        && !branch.is_empty()
        && parts.next().is_none()
        && reference
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-/".contains(&c)))
    .then_some(id)
}

fn evidence(
    apps: &mut [Installation],
    opened: &BTreeMap<String, String>,
    seen: &BTreeMap<String, String>,
) {
    let mut ids = HashMap::new();
    let mut aliases = HashMap::new();
    for app in apps.iter() {
        *ids.entry(app.id.clone()).or_insert(0) += 1;
        for key in [
            app.id.clone(),
            format!("{}.desktop", app.id),
            app.name.clone(),
        ]
        .into_iter()
        .collect::<HashSet<_>>()
        {
            *aliases.entry(key).or_insert(0) += 1;
        }
    }
    for app in apps {
        app.shared = ids[&app.id] > 1;
        if app.shared {
            continue;
        }
        app.seen = seen.get(&app.id).cloned();
        app.requested = [
            app.id.clone(),
            format!("{}.desktop", app.id),
            app.name.clone(),
        ]
        .iter()
        .filter(|key| aliases[*key] == 1)
        .filter_map(|key| opened.get(key))
        .max()
        .cloned();
    }
}

fn related(home: &Path, id: &str) -> Vec<String> {
    if !valid_key(id) {
        return vec![];
    }
    [
        home.join(".var/app"),
        location("XDG_CACHE_HOME", home, ".cache"),
        location("XDG_CONFIG_HOME", home, ".config"),
        location("XDG_DATA_HOME", home, ".local/share"),
    ]
    .into_iter()
    .map(|dir| dir.join(id))
    .filter(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
    .filter_map(|p| p.to_str().map(str::to_owned))
    .collect()
}

pub fn inventory() -> Result<AppInventory> {
    check()?;
    let home = crate::paths::home()?;
    let data = location("XDG_DATA_HOME", &home, ".local/share");
    let profile = location("XDG_STATE_HOME", &home, ".local/state").join("nix/profiles/profile");
    let uid = unsafe { libc::geteuid() };
    let owned = profile.parent().is_some_and(|p| {
        fs::canonicalize(p).is_ok_and(|r| r == p) && fs::metadata(p).is_ok_and(|m| m.uid() == uid)
    }) && fs::symlink_metadata(&profile)
        .is_ok_and(|m| m.is_symlink() && m.uid() == uid)
        && fs::canonicalize(&profile).is_ok_and(|p| p.parent() == Some(Path::new("/nix/store")));
    let manifest: serde_json::Value = fs::read(profile.join("manifest.json"))
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or_default();
    let flat = refs().ok();
    let languages = flat
        .as_ref()
        .and_then(|_| flatpak(&["config", "--user", "--get", "languages"]).ok())
        .filter(|v| v != "*unset*");
    let flatpak = flat
        .as_ref()
        .map(|s| super::hex(&Sha256::digest(format!("{s}\n{languages:?}"))));
    let mut apps = Vec::new();
    let mut runtimes = Vec::new();
    let mut exported = HashSet::new();
    for line in flat.as_deref().unwrap_or_default().lines() {
        let Some((reference, _)) = line.split_once('\t') else {
            continue;
        };
        if reference.starts_with("runtime/") {
            runtimes.push(reference.to_owned());
            continue;
        }
        let Some(id) = flatpak_id(reference) else {
            continue;
        };
        exported.insert(id.to_string());
        let file = data
            .join("flatpak/exports/share/applications")
            .join(format!("{id}.desktop"));
        let name = DesktopEntry::read(&file)
            .map(|e| e.name)
            .unwrap_or_else(|| id.into());
        apps.push(Installation {
            id: id.into(),
            name,
            source: "Flatpak · user".into(),
            path: reference.into(),
            package: Some(reference.into()),
            requested: None,
            seen: None,
            shared: false,
            stamp: super::hex(&Sha256::digest(line)),
            data: related(&home, id),
            remove: Some(Removal::Flatpak(reference.into())),
        });
    }
    let user_exports = data.join("flatpak/exports");
    for entry in DesktopEntry::installations(&profile.join("share/applications")) {
        let Some(id) = entry.id.strip_suffix(".desktop") else {
            continue;
        };
        let path = entry.file;
        let Ok(target) = fs::canonicalize(&path) else {
            continue;
        };
        if exported.contains(id)
            && (path.starts_with(&user_exports) || target.starts_with(data.join("flatpak/app")))
        {
            continue;
        }
        let mut remove = None;
        let mut package = None;
        let source = if path.starts_with(&profile) || path.starts_with(home.join(".nix-profile")) {
            if owned
                && fs::canonicalize(profile.join("share/applications").join(&entry.id))
                    .ok()
                    .as_ref()
                    == Some(&target)
            {
                package = profile_package(&manifest, &target);
                remove = package
                    .clone()
                    .map(|key| Removal::Profile(profile.clone(), key));
            }
            "Nix · user profile"
        } else if path.starts_with("/run/current-system") {
            "NixOS · system configuration"
        } else if path.starts_with("/etc/profiles") || path.starts_with("/nix/var/nix/profiles") {
            "Nix · managed profile"
        } else if target.starts_with("/nix/store") {
            "Nix · store"
        } else if target.starts_with("/var/lib/flatpak") {
            "Flatpak · system"
        } else if path.starts_with(&data) {
            "User launcher"
        } else {
            "System launcher"
        };
        let stamp = super::hex(&Sha256::digest(format!("{path:?}{target:?}{remove:?}")));
        apps.push(Installation {
            id: id.into(),
            name: entry.name,
            source: source.into(),
            path: path.display().to_string(),
            package,
            requested: None,
            seen: None,
            shared: false,
            stamp,
            data: related(&home, id),
            remove,
        });
    }
    let xml = data.join("recently-used.xbel");
    let opened =
        if fs::symlink_metadata(&xml).is_ok_and(|m| m.is_file() && m.len() < 16 * 1024 * 1024) {
            requests(&fs::read(xml).unwrap_or_default())
        } else {
            BTreeMap::new()
        };
    evidence(&mut apps, &opened, &super::activity::records());
    apps.sort_by_cached_key(|a| a.name.to_lowercase());
    Ok(AppInventory {
        apps,
        runtimes,
        languages,
        flatpak,
    })
}

pub fn uninstall(stamp: String) -> Result<Vec<String>> {
    let app = inventory()?
        .apps
        .into_iter()
        .find(|a| a.stamp == stamp)
        .ok_or_else(|| invalid("This installation changed. Refresh Applications."))?;
    match app.remove {
        Some(Removal::Flatpak(reference)) => {
            flatpak(&[
                "uninstall",
                "--user",
                "--app",
                "--no-related",
                "--noninteractive",
                "--assumeyes",
                &reference,
            ])?;
        }
        Some(Removal::Profile(profile, key)) => {
            let path = profile
                .to_str()
                .ok_or_else(|| invalid("Invalid profile."))?;
            super::nix::run("nix", &["profile", "remove", "--profile", path, &key])?;
        }
        None => {
            return Err(invalid(
                "Change this installation in its owning configuration.",
            ))
        }
    }
    Ok(related(&crate::paths::home()?, &app.id))
}

pub fn configure(stamp: String, languages: Option<String>) -> Result<()> {
    if inventory()?.flatpak.as_ref() != Some(&stamp) {
        return Err(invalid("Flatpak changed. Review installed runtimes again."));
    }
    if let Some(language) = languages {
        if language.is_empty() {
            flatpak(&["config", "--user", "--unset", "languages"])?;
        } else {
            if !valid_languages(&language) {
                return Err(invalid(
                    "Use semicolon-separated language codes such as en;de.",
                ));
            }
            flatpak(&["config", "--user", "--set", "languages", &language])?;
        }
    } else {
        flatpak(&[
            "uninstall",
            "--user",
            "--unused",
            "--noninteractive",
            "--assumeyes",
        ])?;
    }
    Ok(())
}
fn valid_languages(value: &str) -> bool {
    value.len() < 256
        && value
            .split(';')
            .all(|s| (2..=3).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requests_keep_only_dates_and_ignore_ambiguous_installations() {
        let xml=br#"<xbel><bookmark href="file:///private"><bookmark:application name="org.test.Editor" modified="2026-03-02T18:00:00Z" exec="private"/><bookmark:application name="org.test.Editor" modified="2024-01-28T17:36:21Z"/></bookmark></xbel>"#;
        let map = requests(xml);
        assert_eq!(map["org.test.Editor"], "2026-03-02");
        let app = || Installation {
            id: "org.test.Editor".into(),
            name: "Editor".into(),
            source: "Example".into(),
            path: String::new(),
            package: None,
            requested: None,
            seen: None,
            shared: false,
            stamp: String::new(),
            data: vec![],
            remove: None,
        };
        let mut pair = [app(), app()];
        evidence(&mut pair, &map, &map);
        assert!(pair
            .iter()
            .all(|a| a.shared && a.requested.is_none() && a.seen.is_none()));
        evidence(&mut pair[..1], &map, &BTreeMap::new());
        assert_eq!(pair[0].requested.as_deref(), Some("2026-03-02"));
        assert!(pair[0].seen.is_none());
        let mut ambiguous = [app(), app()];
        ambiguous[1].id = "other".into();
        ambiguous[1].name = "org.test.Editor.desktop".into();
        evidence(
            &mut ambiguous,
            &BTreeMap::from([("org.test.Editor.desktop".into(), "2026-03-02".into())]),
            &BTreeMap::new(),
        );
        assert!(ambiguous.iter().all(|a| a.requested.is_none()));
    }
    #[test]
    fn only_exact_profile_owners_and_app_refs_are_removable() {
        let mut doc = serde_json::json!({"elements":{"editor":{"active":true,"storePaths":["/nix/store/123-editor"]}}});
        let file = Path::new("/nix/store/123-editor/share/applications/Editor.desktop");
        assert_eq!(profile_package(&doc, file).as_deref(), Some("editor"));
        assert_eq!(
            profile_package(&doc, Path::new("/nix/store/123-editor-other")),
            None
        );
        doc["elements"]["other"] = doc["elements"]["editor"].clone();
        assert_eq!(profile_package(&doc, file), None);
        assert_eq!(
            flatpak_id("app/org.example.Editor/x86_64/stable"),
            Some("org.example.Editor")
        );
        assert_eq!(flatpak_id("runtime/org.example.Editor/x86_64/stable"), None);
        assert_eq!(flatpak_id("--all"), None);
        assert!(valid_languages("en;de"));
        assert!(!valid_languages("en;--all"));
    }
}
