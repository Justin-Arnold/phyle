//! Inventory is read from profile and project links. Store contents are
//! never ordinary cleanup candidates. All changes go through their owner.
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::{Error, ErrorKind, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};

#[derive(Clone, Serialize, specta::Type)]
pub struct NixRoot {
    pub path: String,
    pub store: String,
    pub owner: String,
    pub generation: Option<u64>,
    pub reason: String,
    pub stamp: String,
}

#[derive(Serialize, specta::Type)]
pub struct NixInfo {
    pub roots: Vec<NixRoot>,
    pub system: bool,
    pub standalone: bool,
}

#[derive(Serialize, specta::Type)]
pub struct NixDependency {
    pub path: String,
    pub bytes: u64,
    pub parents: u64,
}

#[derive(Serialize, specta::Type)]
pub struct NixClosure {
    pub dependencies: Vec<NixDependency>,
    pub bytes: u64,
    pub total: usize,
}

#[derive(Serialize, specta::Type)]
pub struct NixGarbage {
    pub count: usize,
    pub sample: Vec<String>,
    pub stamp: String,
    pub result: Option<String>,
}

fn reject(message: &str) -> Error {
    Error::new(ErrorKind::InvalidInput, message)
}

fn program(name: &str) -> Result<PathBuf> {
    if !crate::identity::DISK {
        return Err(reject("Open Phyle Disk first."));
    }
    [
        "/run/current-system/sw/bin",
        "/nix/var/nix/profiles/default/bin",
        "/usr/bin",
    ]
    .iter()
    .map(|base| Path::new(base).join(name))
    .find(|bin| bin.is_file())
    .ok_or_else(|| reject("Nix is unavailable."))
}

pub(super) fn run(program_name: &str, args: &[&str]) -> Result<String> {
    let exe = program(program_name)?;
    let output = Command::new(&exe)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| Error::io("Start Nix", &exe, e))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr);
        return Err(reject(
            text.lines().last().unwrap_or("Nix could not finish."),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn store_path(path: &Path) -> Option<String> {
    let store = fs::canonicalize(path).ok()?;
    (store.parent() == Some(Path::new("/nix/store"))).then(|| store.to_str().map(str::to_owned))?
}

fn root(
    path: &Path,
    store: String,
    owner: &str,
    generation: Option<u64>,
    reason: &str,
) -> Option<NixRoot> {
    let md = fs::symlink_metadata(path).ok()?;
    if !md.is_symlink() {
        return None;
    }
    let mut h = Sha256::new();
    h.update(super::fingerprint(&md));
    h.update(store.as_bytes());
    Some(NixRoot {
        path: path.to_str()?.into(),
        store,
        owner: owner.into(),
        generation,
        reason: reason.into(),
        stamp: super::hex(&h.finalize()),
    })
}

fn list_profile(
    base: &Path,
    owner: &str,
    system: bool,
    protected: &HashSet<String>,
    store: &Path,
) -> Vec<NixRoot> {
    let Some(dir) = base.parent() else {
        return vec![];
    };
    let Some(profile) = base.file_name().and_then(|n| n.to_str()) else {
        return vec![];
    };
    let current = fs::canonicalize(base).ok();
    let uid = unsafe { libc::geteuid() };
    let owned = fs::symlink_metadata(dir).is_ok_and(|md| md.uid() == uid && md.is_dir())
        && fs::canonicalize(dir).is_ok_and(|p| p == dir)
        && fs::symlink_metadata(base).is_ok_and(|md| md.uid() == uid && md.is_symlink());
    let prefix = format!("{profile}-");
    let mut links: Vec<_> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let generation = e
                .file_name()
                .to_str()?
                .strip_prefix(&prefix)?
                .strip_suffix("-link")?
                .parse::<u64>()
                .ok()?;
            let target = fs::canonicalize(e.path()).ok()?;
            if target.parent() != Some(store) {
                return None;
            }
            Some((generation, e.path(), target))
        })
        .collect();
    links.sort_by_key(|(n, _, _)| std::cmp::Reverse(*n));
    let active = links
        .iter()
        .find(|(_, _, target)| current.as_ref() == Some(target))
        .map(|(n, _, _)| *n);
    let rollback = links
        .iter()
        .find(|(n, _, _)| active.is_some_and(|a| *n < a))
        .map(|(n, _, _)| *n);
    links
        .into_iter()
        .filter_map(|(n, path, target)| {
            let reason = if current.as_ref() == Some(&target) {
                "Current profile"
            } else if protected.contains(target.to_str()?) {
                "Booted, running or in use"
            } else if system {
                "System generation · boot menu verification required"
            } else if !owned
                || active.is_none()
                || !fs::symlink_metadata(&path).is_ok_and(|m| m.uid() == uid)
            {
                "Ownership or current generation unverified"
            } else if Some(n) == rollback {
                "Latest rollback"
            } else if Some(n) > active {
                "Newer generation"
            } else {
                ""
            };
            root(&path, target.to_str()?.to_owned(), owner, Some(n), reason)
        })
        .collect()
}

fn profiles(home: &Path) -> Vec<(PathBuf, &'static str)> {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".local/state"));
    let dir = state.join("nix/profiles");
    vec![
        (dir.join("profile"), "User"),
        (dir.join("home-manager"), "Home Manager"),
    ]
}

pub fn inventory() -> Result<NixInfo> {
    program("nix-store")?;
    let home = crate::paths::home()?;
    let mut roots = Vec::new();
    let mut protected = HashSet::new();
    for (p, name) in [
        ("/run/current-system", "Running system"),
        ("/run/booted-system", "Booted system"),
    ] {
        if let Some(store) = store_path(Path::new(p)) {
            protected.insert(store.clone());
            roots.extend(root(Path::new(p), store, "NixOS", None, name));
        }
    }
    let disk = home.join(".local/share/phyle-disk/current");
    if let Some(store) = store_path(&disk) {
        protected.insert(store.clone());
        roots.extend(root(&disk, store, "Phyle Disk", None, "Installed build"));
    }
    let store = Path::new("/nix/store");
    let system = Path::new("/nix/var/nix/profiles/system");
    roots.extend(list_profile(system, "NixOS", true, &protected, store));
    for (profile, owner) in profiles(&home) {
        roots.extend(list_profile(&profile, owner, false, &protected, store));
    }
    let standalone = roots.iter().any(|r| r.owner == "Home Manager");
    let mut seen = HashSet::new();
    for e in fs::read_dir("/nix/var/nix/gcroots/auto")
        .into_iter()
        .flatten()
        .flatten()
    {
        let Ok(path) = fs::read_link(e.path()) else {
            continue;
        };
        if !path.starts_with(&home)
            || !seen.insert(path.clone())
            || !path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n == "result" || n.starts_with("result-"))
        {
            continue;
        }
        if let Some(target) = store_path(&path) {
            roots.extend(root(&path, target, "Project", None, "Build output link"));
        }
    }
    Ok(NixInfo {
        roots,
        system: system.exists(),
        standalone,
    })
}

fn verified(path: &str, stamp: &str) -> Result<NixRoot> {
    inventory()?
        .roots
        .into_iter()
        .find(|r| r.path == path && r.stamp == stamp)
        .ok_or_else(|| reject("This root changed. Refresh and review it again."))
}

pub fn closure(path: &str, stamp: &str) -> Result<NixClosure> {
    let selected = verified(path, stamp)?;
    let output = run(
        "nix",
        &[
            "--extra-experimental-features",
            "nix-command",
            "path-info",
            "--recursive",
            "--json",
            "--json-format",
            "1",
            &selected.store,
        ],
    )?;
    parse_closure(&output)
}

fn parse_closure(text: &str) -> Result<NixClosure> {
    let paths: BTreeMap<String, serde_json::Value> =
        serde_json::from_str(text).map_err(|_| reject("Cannot read these Nix path details."))?;
    let mut parents = BTreeMap::new();
    for (path, info) in &paths {
        for item in info["references"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r.as_str())
        {
            if item != path {
                *parents.entry(item.to_owned()).or_insert(0_u64) += 1;
            }
        }
    }
    let mut dependencies: Vec<_> = paths
        .into_iter()
        .map(|(path, info)| NixDependency {
            bytes: info["narSize"].as_u64().unwrap_or_default(),
            parents: parents.get(&path).copied().unwrap_or_default(),
            path,
        })
        .collect();
    let bytes = dependencies.iter().map(|d| d.bytes).sum();
    let total = dependencies.len();
    dependencies.sort_by_key(|d| std::cmp::Reverse(d.bytes));
    dependencies.truncate(200);
    Ok(NixClosure {
        dependencies,
        bytes,
        total,
    })
}

pub fn remove_old(path: &str, stamp: &str) -> Result<()> {
    let item = verified(path, stamp)?;
    let generation = item
        .generation
        .filter(|_| item.reason.is_empty())
        .ok_or_else(|| reject("This generation is protected."))?;
    let (base, _) = profiles(&crate::paths::home()?)
        .into_iter()
        .find(|(_, owner)| *owner == item.owner)
        .ok_or_else(|| reject("Only user profiles are supported."))?;
    let profile = base
        .to_str()
        .ok_or_else(|| reject("Cannot read profile path."))?;
    let n = generation.to_string();
    run(
        "nix-env",
        &[
            "--profile",
            profile,
            "--delete-generations",
            &n,
            "--dry-run",
        ],
    )?;
    let fresh = verified(path, stamp)?;
    if !fresh.reason.is_empty() || fresh.generation != Some(generation) {
        return Err(reject("The rollback choices changed."));
    }
    run(
        "nix-env",
        &["--profile", profile, "--delete-generations", &n],
    )?;
    if fs::symlink_metadata(path).is_ok() {
        return Err(reject("Nix kept this generation."));
    }
    Ok(())
}

pub fn garbage(approved: Option<String>) -> Result<NixGarbage> {
    let output = run("nix-store", &["--gc", "--print-dead"])?;
    let mut paths: Vec<_> = output
        .lines()
        .filter(|s| s.starts_with("/nix/store/"))
        .map(str::to_owned)
        .collect();
    paths.sort();
    let stamp = super::hex(&Sha256::digest(paths.join("\n")));
    let result = if let Some(checked) = approved {
        if checked != stamp || paths.is_empty() {
            return Err(reject(
                "The set of unused store paths changed. Review it again.",
            ));
        }
        let report = run("nix-store", &["--gc"])?;
        Some(
            report
                .lines()
                .last()
                .unwrap_or("Collection completed.")
                .to_owned(),
        )
    } else {
        None
    };
    let count = paths.len();
    paths.truncate(100);
    Ok(NixGarbage {
        count,
        sample: paths,
        stamp,
        result,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scratch::Scratch;
    use std::os::unix::fs::symlink;
    #[test]
    fn protects_current_rollback_pending_and_every_system_generation() {
        let d = Scratch::new("profiles");
        let store = d.join("store");
        fs::create_dir(&store).unwrap();
        for i in 1..5 {
            let target = store.join(i.to_string());
            fs::create_dir(&target).unwrap();
            symlink(&target, d.join(format!("profile-{i}-link"))).unwrap();
        }
        symlink("profile-3-link", d.join("profile")).unwrap();
        let list =
            |system| list_profile(&d.join("profile"), "test", system, &HashSet::new(), &store);
        let items = list(false);
        assert_eq!(items.iter().filter(|r| r.reason.is_empty()).count(), 1);
        assert_eq!(items[3].generation, Some(1));
        assert!(list(true).iter().all(|r| !r.reason.is_empty()));
        fs::remove_file(d.join("profile")).unwrap();
        assert!(list(false).iter().all(|r| !r.reason.is_empty()));
    }
    #[test]
    fn a_shared_dependency_counts_once() {
        let graph = r#"{"/a":{"narSize":10,"references":["/b"]},"/b":{"narSize":50},"/c":{"narSize":5,"references":["/b"]}}"#;
        let result = parse_closure(graph).unwrap();
        assert_eq!(result.bytes, 65);
        assert_eq!(result.dependencies[0].parents, 2);
    }
}
