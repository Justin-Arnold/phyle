//! Turning a saved remote into an OpenDAL operator: which service it uses,
//! the options passed to it, and, for SMB and password SFTP, the GVFS mount
//! it's rooted at.

use std::path::PathBuf;

use opendal::Operator;

use crate::error::{Error, ErrorKind, Result};
use crate::remote::sftp_mount::{is_password_sftp_config, sftp_password_fs_operator_options};
use crate::remote::smb::{is_smb_scheme, smb_fs_operator_options};
use crate::remote::{remote_root_uri, RemoteConfig};

/// An operator for a remote, and the local folder it reaches the remote
/// through when it has one.
pub struct Built {
    pub op: Operator,
    pub mount: Option<PathBuf>,
}

/// Builds the operator for `config`. For SMB and password SFTP this mounts
/// the share with GVFS first if it isn't mounted, which can take a while, so
/// it belongs on the blocking pool.
pub fn build(config: &RemoteConfig) -> Result<Built> {
    config.validate()?;
    let scheme = config.scheme.to_ascii_lowercase();

    if let Some(options) = local_options(config, &scheme)? {
        let mount = local_root(&options);
        let op = Operator::via_iter("fs", options).map_err(|error| init_error(config, error))?;
        return Ok(Built { op, mount });
    }

    let op = Operator::via_iter(scheme, service_options(config))
        .map_err(|error| init_error(config, error))?;
    Ok(Built { op, mount: None })
}

/// The local folder `config` would be rooted at, mounting it if it has to.
/// `None` for a remote OpenDAL reaches over the network.
pub fn mount_root(config: &RemoteConfig) -> Result<Option<PathBuf>> {
    let scheme = config.scheme.to_ascii_lowercase();
    Ok(local_options(config, &scheme)?.and_then(|options| local_root(&options)))
}

/// Whether `config` is reached through a local folder: a plain `fs` remote,
/// or a GVFS mount.
pub fn is_local(config: &RemoteConfig) -> bool {
    let scheme = config.scheme.to_ascii_lowercase();
    scheme == "fs" || is_smb_scheme(&scheme) || is_password_sftp_config(config)
}

/// The `fs` service options for a remote reached through a local folder,
/// mounting SMB and password SFTP as a side effect.
fn local_options(config: &RemoteConfig, scheme: &str) -> Result<Option<Vec<(String, String)>>> {
    if is_smb_scheme(scheme) {
        return smb_fs_operator_options(config).map(Some);
    }

    if is_password_sftp_config(config) {
        return sftp_password_fs_operator_options(config).map(Some);
    }

    if scheme == "fs" {
        return Ok(Some(service_options(config)));
    }

    Ok(None)
}

/// A remote's saved options as OpenDAL takes them, with its root.
pub fn service_options(config: &RemoteConfig) -> Vec<(String, String)> {
    let mut options: Vec<(String, String)> = config
        .options
        .iter()
        .filter_map(|(key, value)| {
            let key = key.trim();
            if key.is_empty() || is_reserved(key) {
                return None;
            }
            Some((key.to_string(), value.clone()))
        })
        .collect();

    // OpenDAL 0.60 lists a WebDAV tree in one `Depth: infinity` request,
    // which nginx and ownCloud refuse; walk it a level at a time instead, as
    // earlier versions did, unless the remote says otherwise.
    if config.scheme.eq_ignore_ascii_case("webdav")
        && !options
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("disable_depth_infinity"))
    {
        options.push(("disable_depth_infinity".to_string(), "true".to_string()));
    }

    if let Some(root) = config.root.as_ref().filter(|root| !root.trim().is_empty()) {
        options.push(("root".to_string(), root.clone()));
    }

    options
}

/// Option keys that OpenDAL 0.60 reads as settings for itself (its layers and
/// contexts) rather than for the service. A saved remote never means those.
fn is_reserved(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    key == "layers" || key.starts_with("layer.") || key.starts_with("context.")
}

fn local_root(options: &[(String, String)]) -> Option<PathBuf> {
    options
        .iter()
        .rev()
        .find(|(key, value)| key.eq_ignore_ascii_case("root") && !value.trim().is_empty())
        .map(|(_, value)| PathBuf::from(value))
}

fn init_error(config: &RemoteConfig, error: opendal::Error) -> Error {
    Error::new(
        ErrorKind::RemoteFailed,
        format!(
            "Unable to initialize remote volume '{}': {error}",
            config.name
        ),
    )
    .at(remote_root_uri(&config.id))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn config(scheme: &str, options: &[(&str, &str)]) -> RemoteConfig {
        RemoteConfig {
            id: "r".to_string(),
            name: "R".to_string(),
            scheme: scheme.to_string(),
            root: Some("/base".to_string()),
            options: options
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect::<HashMap<_, _>>(),
        }
    }

    fn sorted(mut options: Vec<(String, String)>) -> Vec<(String, String)> {
        options.sort();
        options
    }

    #[test]
    fn opendal_s_own_keys_never_reach_it_from_a_saved_remote() {
        let options = service_options(&config(
            "s3",
            &[
                ("bucket", "b"),
                ("layers", "retry"),
                ("Layer.retry.max_times", "9"),
                ("context.http", "x"),
                ("", "empty"),
            ],
        ));

        assert_eq!(
            sorted(options),
            vec![
                ("bucket".to_string(), "b".to_string()),
                ("root".to_string(), "/base".to_string()),
            ]
        );
    }

    #[test]
    fn webdav_walks_a_level_at_a_time_unless_the_remote_says_otherwise() {
        let options = service_options(&config("webdav", &[("endpoint", "https://h/")]));
        assert!(options.contains(&("disable_depth_infinity".to_string(), "true".to_string())));

        let options = service_options(&config(
            "WebDAV",
            &[
                ("endpoint", "https://h/"),
                ("disable_depth_infinity", "false"),
            ],
        ));
        assert_eq!(
            options
                .iter()
                .filter(|(key, _)| key == "disable_depth_infinity")
                .collect::<Vec<_>>(),
            vec![&("disable_depth_infinity".to_string(), "false".to_string())]
        );

        let options = service_options(&config("s3", &[("bucket", "b")]));
        assert!(!options
            .iter()
            .any(|(key, _)| key == "disable_depth_infinity"));
    }
}
