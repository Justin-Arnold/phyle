//! Findings describe evidence and impact. Only recognized rebuildable
//! data is eligible for collection. Uncertain and managed data stays here.
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, SystemTime};

use super::{Row, Tree};
use crate::error::Result;
use serde::Serialize;

#[derive(Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct JunkFinding {
    pub item: Row,
    pub category: String,
    pub owner: String,
    pub reason: String,
    pub impact: String,
    pub collect: bool,
}

#[derive(Serialize, specta::Type)]
pub struct JunkPage {
    pub findings: Vec<JunkFinding>,
    pub total: usize,
}

struct Evidence<'a> {
    category: &'static str,
    owner: &'a str,
    reason: &'static str,
    impact: &'static str,
    collect: bool,
}

fn old(path: &Path, days: u64) -> bool {
    fs::symlink_metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| SystemTime::now().duration_since(t).ok())
        .is_some_and(|age| age >= Duration::from_secs(days * 86_400))
}

fn header(path: &Path, offset: u64) -> Option<Vec<u8>> {
    let mut file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    if offset > 0 {
        file.seek(SeekFrom::Start(offset)).ok()?;
    }
    let mut bytes = vec![0; 128];
    let count = file.read(&mut bytes).ok()?;
    bytes.truncate(count);
    Some(bytes)
}

fn tagged(p: &Path) -> bool {
    header(&p.join("CACHEDIR.TAG"), 0)
        .is_some_and(|bytes| bytes.starts_with(b"Signature: 8a477f597d28d172789f06886806bc55"))
}

fn archive(p: &Path) -> bool {
    let Some(bytes) = header(p, 0) else {
        return false;
    };
    bytes.starts_with(b"PK\x03\x04")
        || bytes.starts_with(b"\x1f\x8b")
        || bytes.starts_with(b"7z\xbc\xaf\x27\x1c")
        || bytes.starts_with(b"\xfd7zXZ\x00")
        || bytes.starts_with(b"!<arch>")
        || bytes.starts_with(b"MZ")
        || header(p, 32769).is_some_and(|b| b.starts_with(b"CD001"))
}

fn regular(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_file())
}
fn directory(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir())
}

fn managed(p: &Path) -> bool {
    [
        ".npm/_cacache",
        ".cache/pip/http-v2",
        ".cargo/registry/cache",
        ".local/share/flatpak/repo",
    ]
    .iter()
    .any(|suffix| p.ends_with(suffix))
}

fn classify(p: &Path, folder: bool, link: bool) -> Option<Evidence<'_>> {
    let parent = p.parent()?;
    let name = p.file_name()?.to_str()?;
    if link {
        let target = fs::read_link(p).ok()?;
        // A missing sibling on this filesystem is verifiable. A link to
        // another folder might simply point to an offline drive.
        if target.components().count() == 1
            && target.is_relative()
            && fs::symlink_metadata(parent.join(target))
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Some(Evidence {
                category: "Orphaned links",
                owner: "Symbolic link",
                reason: "The target is missing from this folder.",
                impact: "Removing the link loses its saved destination. Check it first.",
                collect: false,
            });
        }
        return None;
    }
    if folder {
        let project = parent
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("Project");
        let build = match name {
            "target"
                if regular(&parent.join("Cargo.toml"))
                    && (regular(&p.join(".rustc_info.json")) || tagged(p)) =>
            {
                Some((
                    "Rust build output",
                    "Cargo will rebuild compiled dependencies.",
                ))
            }
            "node_modules"
                if regular(&parent.join("package.json"))
                    && ["package-lock.json", "yarn.lock", "pnpm-lock.yaml"]
                        .iter()
                        .any(|file| regular(&parent.join(file))) =>
            {
                Some((
                    "Installed JavaScript dependencies",
                    "Reinstall dependencies before running the project.",
                ))
            }
            ".venv" | "venv" if regular(&p.join("pyvenv.cfg")) => Some((
                "Python virtual environment",
                "Save dependencies first. Local packages may be hard to reproduce.",
            )),
            _ => None,
        };
        if let Some((reason, impact)) = build {
            return Some(Evidence {
                category: "Developer projects",
                owner: project,
                reason,
                impact,
                collect: name == "target" && tagged(p),
            });
        }
        let manager = if p.ends_with(".npm/_cacache") && directory(&p.join("content-v2")) {
            Some("npm")
        } else if p.ends_with(".cache/pip/http-v2") {
            Some("pip")
        } else if p.ends_with(".cargo/registry/cache") {
            Some("Cargo")
        } else if p.ends_with(".local/share/flatpak/repo") && directory(&p.join("objects")) {
            Some("Flatpak")
        } else {
            None
        };
        if let Some(owner) = manager {
            return Some(Evidence {
                category: "Package managers",
                owner,
                reason: "Storage maintained by the package manager.",
                impact: "Use the manager to check unused data. Downloads may be needed again.",
                collect: false,
            });
        }
        if p.ends_with(".cache/thumbnails")
            && ["normal", "large", "x-large", "xx-large"]
                .iter()
                .any(|v| directory(&p.join(v)))
        {
            return Some(Evidence {
                category: "Application caches",
                owner: "Desktop",
                reason: "Thumbnail cache with size-specific previews.",
                impact: "File previews will be generated again.",
                collect: true,
            });
        }
        if p.ancestors().any(|q| q.ends_with(".cache"))
            && (name == "Cache_Data" && regular(&p.join("index"))
                || name == "cache2" && directory(&p.join("entries"))
                || tagged(p))
        {
            return Some(Evidence {
                category: "Application caches",
                owner: project,
                reason: "Recognized cache layout or cache directory tag.",
                impact: "Close the application first. Cached data may need to be downloaded again.",
                collect: true,
            });
        }
        if parent.ends_with(".config")
            && old(p, 90)
            && (regular(&p.join("Preferences")) || regular(&p.join("settings.json")))
        {
            return Some(Evidence {
                category: "Application leftovers",
                owner: name,
                reason: "Settings in an old configuration folder. Installation status is unknown.",
                impact: "May contain settings or personal data. Check for other installations.",
                collect: false,
            });
        }
        return None;
    }
    let downloads = parent.ends_with("Downloads");
    if downloads && (name.ends_with(".part") || name.ends_with(".crdownload")) && old(p, 7) {
        return Some(Evidence {
            category: "Temporary files",
            owner: "Browser",
            reason: "An unfinished download with no recent modification.",
            impact: "It may still be resumable. Check your downloads in the browser.",
            collect: false,
        });
    }
    if downloads && old(p, 90) && archive(p) {
        return Some(Evidence{category:"Forgotten downloads",owner:"Downloads",reason:"Installer, archive or disk image with a recognized header, unchanged for at least 90 days.",impact:"It could be your only copy. Inspect the contents first.",collect:false});
    }
    if p.starts_with("/var/log")
        && name.ends_with(".gz")
        && header(p, 0).is_some_and(|b| b.starts_with(b"\x1f\x8b"))
        || p.starts_with("/var/crash") && name.ends_with(".crash")
    {
        return Some(Evidence {
            category: "System diagnostics",
            owner: "System",
            reason: "Archived log or crash report.",
            impact: "May be needed for troubleshooting. Follow the system log retention policy.",
            collect: false,
        });
    }
    None
}

pub(super) struct Snapshot {
    folder: u32,
    entries: Vec<JunkFinding>,
}

impl Tree {
    pub fn junk(&self, folder: u32, offset: usize) -> Result<JunkPage> {
        // Freeze evidence (including age thresholds) across pages of this scan.
        let mut cache = self.1.lock().unwrap();
        if cache.as_ref().is_none_or(|s| s.folder != folder) {
            *cache = Some(Snapshot {
                folder,
                entries: self.classified(folder)?,
            });
        }
        let entries = &cache.as_ref().unwrap().entries;
        Ok(JunkPage {
            total: entries.len(),
            findings: entries.iter().skip(offset).take(100).cloned().collect(),
        })
    }
    fn classified(&self, folder: u32) -> Result<Vec<JunkFinding>> {
        let start = folder as usize;
        let root = self
            .0
            .get(start)
            .filter(|n| n.folder)
            .ok_or_else(super::expired)?;
        let mut found = vec![];
        let mut i = start;
        while i < root.end {
            let n = &self.0[i];
            if n.mount
                || n.path.starts_with("/nix")
                || n.path.ancestors().any(|p| {
                    p.file_name()
                        .is_some_and(|s| s.as_encoded_bytes().starts_with(b".phyle-"))
                })
            {
                i = n.end;
                continue;
            }
            if let Some(mut evidence) = classify(&n.path, n.folder, n.link) {
                if evidence.collect
                    && (n.path.ancestors().any(managed)
                        || self.0[i + 1..n.end]
                            .iter()
                            .any(|child| managed(&child.path)))
                {
                    evidence.collect = false;
                    evidence.impact =
                        "Includes package manager data. Review it with the package manager.";
                }
                found.push((i, evidence));
                i = n.end;
            } else {
                i += 1;
            }
        }
        found.sort_by_key(|(id, _)| std::cmp::Reverse(self.0[*id].disk));
        Ok(found
            .into_iter()
            .map(|(index, e)| {
                let item = self.row(index);
                JunkFinding {
                    category: e.category.into(),
                    owner: e.owner.into(),
                    reason: e.reason.into(),
                    impact: e.impact.into(),
                    collect: e.collect && !item.protected && !item.shared,
                    item,
                }
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::scratch::Scratch;
    use crate::disk::{scan, Progress};
    #[test]
    fn a_tag_cannot_authorize_packages_or_a_linked_marker() {
        let d = Scratch::new("managed");
        fs::create_dir_all(d.join(".cache/pip/http-v2")).unwrap();
        fs::write(
            d.join(".cache/pip/CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55",
        )
        .unwrap();
        fs::create_dir_all(d.join(".cache/thumbnails")).unwrap();
        std::os::unix::fs::symlink(d.join(".cache/pip"), d.join(".cache/thumbnails/normal"))
            .unwrap();
        let tree = scan(&d, &Progress::default()).unwrap();
        let page = tree.junk(0, 0).unwrap();
        assert_eq!(page.total, 1);
        assert!(!page.findings[0].collect);
        fs::remove_file(d.join(".cache/pip/CACHEDIR.TAG")).unwrap();
        assert_eq!(tree.junk(0, 0).unwrap().findings[0].item.name, "pip");
    }

    #[test]
    fn requires_structural_evidence_and_excludes_recoverable_work() {
        let d = Scratch::new("findings");
        for folder in [
            "project/target",
            "other/target",
            "Downloads",
            ".cache/thumbnails/normal",
            ".phyle-stage/.cache/thumbnails/normal",
            ".npm/_cacache/content-v2",
        ] {
            fs::create_dir_all(d.join(folder)).unwrap();
        }
        fs::write(d.join("project/Cargo.toml"), "").unwrap();
        fs::write(
            d.join("project/target/CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55",
        )
        .unwrap();
        fs::write(d.join("Downloads/active.part"), "running").unwrap();
        fs::write(d.join("Downloads/report.zip"), "saved document").unwrap();
        std::os::unix::fs::symlink("/media/absent/target", d.join("offline")).unwrap();
        std::os::unix::fs::symlink("missing", d.join("broken")).unwrap();
        let page = scan(&d, &Progress::default()).unwrap().junk(0, 0).unwrap();
        assert_eq!(page.total, 4);
        assert_eq!(page.findings.iter().filter(|f| f.collect).count(), 2);
        assert!(page.findings.iter().any(|f| f.owner == "npm" && !f.collect));
        assert!(page
            .findings
            .iter()
            .any(|f| f.item.name == "broken" && !f.collect));
    }
}
