//! The places a job works on, which decide whose turn it waits for: the
//! physical disks behind local paths, and the servers behind remotes.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::request::{JobKind, JobRequest};
use crate::drives::storage::{self, Disks};
use crate::location::Location;
use crate::provider::sftp::target::Target as SftpTarget;
use crate::provider::smb::is_smb_scheme;
use crate::provider::smb::target::Target as SmbTarget;
use crate::remote::Remotes;

/// A disk or server. Two jobs sharing one take turns.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Place(String);

impl Place {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into())
    }

    pub fn name(&self) -> &str {
        &self.0
    }
}

/// Where a path is, before its disks are looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Spot {
    Local(PathBuf),
    Place(Place),
}

/// The places of `request`. Remotes are looked up in `remotes`; local
/// paths are followed to their disks off the async runtime.
pub async fn places_of(request: &JobRequest, remotes: &Remotes) -> Vec<Place> {
    let spots = spots_of(request, remotes);
    let found = crate::jobs::blocking(move || Ok(resolve(spots, storage::disks_of)))
        .await
        .unwrap_or_default();
    found.into_iter().collect()
}

/// Where each of the request's paths is, plus the temporary folder an
/// archive job works in.
pub(super) fn spots_of(request: &JobRequest, remotes: &Remotes) -> Vec<Spot> {
    let mut spots: Vec<Spot> = request
        .paths()
        .iter()
        .map(|path| spot_of(path, remotes))
        .collect();

    if matches!(request.kind(), JobKind::Archive | JobKind::Extract) {
        spots.push(Spot::Local(std::env::temp_dir()));
    }

    spots
}

fn spot_of(path: &str, remotes: &Remotes) -> Spot {
    match Location::parse(path) {
        Location::Local(path) => Spot::Local(path),
        Location::Archive(archive) => Spot::Local(archive.file().to_path_buf()),
        Location::Remote(remote) => match remotes.config(&remote.remote) {
            Ok(config) if config.scheme.eq_ignore_ascii_case("fs") => {
                match config.root.as_deref() {
                    Some(root) => {
                        Spot::Local(Path::new(root).join(remote.inner.trim_start_matches('/')))
                    }
                    None => Spot::Place(Place::new(format!("remote:{}", remote.remote))),
                }
            }
            Ok(config) if is_smb_scheme(&config.scheme) => match SmbTarget::of(&config) {
                Ok(target) => Spot::Place(server(&target.host, target.port)),
                Err(_) => Spot::Place(Place::new(format!("remote:{}", remote.remote))),
            },
            Ok(config) if config.scheme.eq_ignore_ascii_case("sftp") => {
                match SftpTarget::of(&config) {
                    Ok(target) => Spot::Place(server(&target.host, target.port.unwrap_or(22))),
                    Err(_) => Spot::Place(Place::new(format!("remote:{}", remote.remote))),
                }
            }
            _ => Spot::Place(Place::new(format!("remote:{}", remote.remote))),
        },
    }
}

fn server(host: &str, port: u16) -> Place {
    Place::new(format!(
        "server:{}:{port}",
        host.trim().trim_end_matches('.').to_ascii_lowercase()
    ))
}

/// The places of `spots`, with `disks` finding a local path's disks. A
/// path whose filesystem can't be found shares one place with every other
/// such path.
pub(super) fn resolve<F>(spots: Vec<Spot>, disks: F) -> BTreeSet<Place>
where
    F: Fn(&str) -> Option<Disks>,
{
    let mut places = BTreeSet::new();

    for spot in spots {
        match spot {
            Spot::Place(place) => {
                places.insert(place);
            }
            Spot::Local(path) => match disks(&path.to_string_lossy()) {
                Some(Disks::Block(names)) if !names.is_empty() => {
                    places.extend(
                        names
                            .into_iter()
                            .map(|name| Place::new(format!("disk:{name}"))),
                    );
                }
                Some(Disks::Mount(source)) => {
                    places.insert(Place::new(format!("mount:{source}")));
                }
                _ => {
                    places.insert(Place::new("local"));
                }
            },
        }
    }

    places
}
