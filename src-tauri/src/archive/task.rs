//! Creating and extracting archives as jobs: remote sources are downloaded
//! first and a remote destination is uploaded to after, and with a sudo
//! password the local work runs as root.

use std::ffi::OsStr;
use std::path::PathBuf;

use crate::archive::{self, PackOptions};
use crate::backend;
use crate::copier::Symlinks;
use crate::error::Result;
use crate::jobs::{self, JobCtx, TransferControl};
use crate::location::Location;
use crate::remote::staging::{self, Workspace};
use crate::remote::{RemoteRef, Remotes};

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
    let remote_destination = RemoteRef::parse(&destination);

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
            archive::pack_staged(
                &paths,
                &destination,
                overwrite,
                &options,
                local_job.output_stage().as_deref(),
                |progress| local_job.progress(progress),
                || local_job.should_stop(),
            )
        },
        move |sudo| {
            let (job, paths, destination, options) = as_root;
            let sudo = sudo.stopped_by(job.control().cloned());
            job.checkpoint(None)?;
            job.started();
            let stage = job.output_prefix();
            sudo.pack_staged(&paths, &destination, overwrite, &options, stage.as_deref())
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
    let remote_destination = RemoteRef::parse(&destination_directory);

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
                |path| local_job.stage_of(path, None),
                |progress| local_job.progress(progress),
                || local_job.should_stop(),
            )
        },
        move |sudo| {
            let (job, paths, destination_directory) = as_root;
            let sudo = sudo.stopped_by(job.control().cloned());
            job.checkpoint(None)?;
            job.started();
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
    remote_destination: Option<RemoteRef>,
) -> Result<()> {
    let workspace = Workspace::new("archive")?;
    // Downloads and uploads stop for the job's pause and cancel too.
    let ctl = TransferControl::of(job);
    let local_paths = staging::stage_sources(remotes, &paths, &workspace, &ctl).await?;
    let local_destination = match remote_destination.as_ref() {
        Some(remote) => workspace
            .child(&staging::leaf_name(remote, "archive"))
            .to_string_lossy()
            .into_owned(),
        None => destination,
    };
    let built = PathBuf::from(&local_destination);
    let pack_job = job.clone();

    // A remote archive is built in the workspace; only a local one needs
    // the job's own stage.
    let stage = remote_destination
        .is_none()
        .then(|| pack_job.output_stage())
        .flatten();
    jobs::blocking(move || {
        archive::pack_staged(
            &local_paths,
            &local_destination,
            overwrite,
            &options,
            stage.as_deref(),
            |progress| pack_job.progress(progress),
            || pack_job.should_stop(),
        )
    })
    .await?;

    if let Some(remote_destination) = remote_destination {
        remotes
            .upload_with(
                &built,
                remote_destination,
                overwrite,
                Symlinks::Preserve,
                &ctl,
            )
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
    remote_destination: Option<RemoteRef>,
) -> Result<Vec<String>> {
    let workspace = Workspace::new("unarchive")?;
    // Downloads and uploads stop for the job's pause and cancel too.
    let ctl = TransferControl::of(job);
    let local_paths = staging::stage_sources(remotes, &paths, &workspace, &ctl).await?;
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

    // The downloaded copies are named for the archives they came from.
    let names: std::collections::HashMap<String, Option<String>> = local_paths
        .iter()
        .zip(&paths)
        .map(|(local, path)| (local.clone(), job.stage_of(path, None)))
        .collect();
    let folders = jobs::blocking(move || {
        archive::unpack(
            &local_paths,
            &local_destination,
            |path| names.get(path).cloned().flatten(),
            |progress| unpack_job.progress(progress),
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
        let target = RemoteRef {
            remote: remote_destination.remote.clone(),
            inner: staging::join(&remote_destination.inner, name),
        };
        remotes
            .upload_with(&folder, target.clone(), false, Symlinks::Preserve, &ctl)
            .await?;
        uploaded.push(target.uri());
    }

    Ok(uploaded)
}
