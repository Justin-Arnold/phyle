//! Creating and extracting archives as jobs: remote sources are downloaded
//! first and a remote destination is uploaded to after, and with a sudo
//! password the local work runs as root.

use std::ffi::OsStr;
use std::path::PathBuf;

use crate::archive::{self, PackOptions};
use crate::backend;
use crate::copier::Symlinks;
use crate::error::Result;
use crate::jobs::{self, JobCtx};
use crate::location::Location;
use crate::remote::staging::{self, Workspace};
use crate::remote::{RemotePath, Remotes};

/// The job operation creating an archive reports progress under.
const CREATING: &str = "archive";
/// The job operation extracting archives reports progress under.
const EXTRACTING: &str = "unarchive";

/// Writes `paths` into a new archive at `destination`.
pub async fn create(
    job: &JobCtx,
    remotes: &Remotes,
    paths: Vec<String>,
    destination: String,
    options: Option<PackOptions>,
    overwrite: bool,
    sudo_password: Option<String>,
) -> Result<()> {
    refuse_archive_paths(&paths, &destination)?;
    let options = options.unwrap_or_default();
    let remote_destination = RemotePath::parse(&destination);

    if has_remote(&paths) || remote_destination.is_some() {
        return create_staged(
            job,
            remotes,
            paths,
            destination,
            options,
            overwrite,
            remote_destination,
        )
        .await;
    }

    let as_root = (
        job.clone(),
        paths.clone(),
        destination.clone(),
        options.clone(),
    );
    let local_job = job.clone();
    backend::with_sudo(
        sudo_password,
        move || {
            archive::pack(
                &paths,
                &destination,
                overwrite,
                &options,
                |progress| local_job.progress(CREATING, progress),
                || local_job.should_stop(),
            )
        },
        move |sudo| {
            let (job, paths, destination, options) = as_root;
            job.checkpoint(None)?;
            job.started(CREATING);
            sudo.pack(&paths, &destination, overwrite, &options)
        },
    )
    .await
}

/// Extracts each archive in `paths` into its own folder in
/// `destination_directory`, returning those folders.
pub async fn extract(
    job: &JobCtx,
    remotes: &Remotes,
    paths: Vec<String>,
    destination_directory: String,
    sudo_password: Option<String>,
) -> Result<Vec<String>> {
    refuse_archive_paths(&paths, &destination_directory)?;
    let remote_destination = RemotePath::parse(&destination_directory);

    if has_remote(&paths) || remote_destination.is_some() {
        return extract_staged(
            job,
            remotes,
            paths,
            destination_directory,
            remote_destination,
        )
        .await;
    }

    let as_root = (job.clone(), paths.clone(), destination_directory.clone());
    let local_job = job.clone();
    backend::with_sudo(
        sudo_password,
        move || {
            archive::unpack(
                &paths,
                &destination_directory,
                |progress| local_job.progress(EXTRACTING, progress),
                || local_job.should_stop(),
            )
        },
        move |sudo| {
            let (job, paths, destination_directory) = as_root;
            job.checkpoint(None)?;
            job.started(EXTRACTING);
            sudo.unpack(&paths, &destination_directory)
        },
    )
    .await
}

/// Refuses a source or destination inside an archive, which is read-only.
fn refuse_archive_paths(paths: &[String], destination: &str) -> Result<()> {
    let inside = paths
        .iter()
        .map(String::as_str)
        .chain([destination])
        .find(|path| Location::is_archive(path));

    match inside {
        Some(path) => Err(archive::read_only(path)),
        None => Ok(()),
    }
}

fn has_remote(paths: &[String]) -> bool {
    paths.iter().any(|path| Location::is_remote(path))
}

/// Creates the archive from local copies of the sources in a workspace,
/// then uploads it when the destination is remote.
async fn create_staged(
    job: &JobCtx,
    remotes: &Remotes,
    paths: Vec<String>,
    destination: String,
    options: PackOptions,
    overwrite: bool,
    remote_destination: Option<RemotePath>,
) -> Result<()> {
    let workspace = Workspace::new("archive")?;
    let local_paths = staging::stage_sources(remotes, &paths, &workspace).await?;
    let local_destination = match remote_destination.as_ref() {
        Some(remote) => workspace
            .child(&staging::leaf_name(remote, "archive"))
            .to_string_lossy()
            .into_owned(),
        None => destination,
    };
    let built = PathBuf::from(&local_destination);
    let pack_job = job.clone();

    jobs::blocking(move || {
        archive::pack(
            &local_paths,
            &local_destination,
            overwrite,
            &options,
            |progress| pack_job.progress(CREATING, progress),
            || pack_job.should_stop(),
        )
    })
    .await?;

    if let Some(remote_destination) = remote_destination {
        remotes
            .upload(&built, remote_destination, overwrite, Symlinks::Preserve)
            .await?;
    }

    Ok(())
}

/// Extracts local copies of the archives in a workspace, then, when the
/// destination is remote, uploads each folder and returns the remote ones.
async fn extract_staged(
    job: &JobCtx,
    remotes: &Remotes,
    paths: Vec<String>,
    destination_directory: String,
    remote_destination: Option<RemotePath>,
) -> Result<Vec<String>> {
    let workspace = Workspace::new("unarchive")?;
    let local_paths = staging::stage_sources(remotes, &paths, &workspace).await?;
    let local_destination = if remote_destination.is_some() {
        workspace
            .path()
            .join("extracted")
            .to_string_lossy()
            .into_owned()
    } else {
        destination_directory
    };
    let unpack_job = job.clone();

    let folders = jobs::blocking(move || {
        archive::unpack(
            &local_paths,
            &local_destination,
            |progress| unpack_job.progress(EXTRACTING, progress),
            || unpack_job.should_stop(),
        )
    })
    .await?;

    let Some(remote_destination) = remote_destination else {
        return Ok(folders);
    };

    let mut uploaded = Vec::new();

    for folder in folders {
        let folder = PathBuf::from(folder);
        let name = folder
            .file_name()
            .and_then(OsStr::to_str)
            .unwrap_or("extracted");
        let target = RemotePath {
            remote_id: remote_destination.remote_id.clone(),
            path: staging::join(&remote_destination.path, name),
        };
        remotes
            .upload(&folder, target.clone(), false, Symlinks::Preserve)
            .await?;
        uploaded.push(target.uri());
    }

    Ok(uploaded)
}
