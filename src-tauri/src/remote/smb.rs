use std::collections::HashMap;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use url::Url;

use crate::error::{Error, ErrorKind, Result};
use crate::remote::gio_mount::{self, Login, MountFailure};
use crate::remote::RemoteConfig;

const SMB_SCHEMES: [&str; 2] = ["smb", "cifs"];
static OWNED_SMB_MOUNTS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq)]
struct SmbShare {
    server: String,
    port: Option<u16>,
    share: String,
    root: String,
    username: Option<String>,
    password: Option<String>,
    domain: Option<String>,
}

impl SmbShare {
    fn login(&self) -> Login {
        Login {
            user: self.username.clone(),
            domain: self.domain.clone(),
            password: self.password.clone(),
        }
    }
}

pub fn is_smb_scheme(scheme: &str) -> bool {
    SMB_SCHEMES.contains(&scheme.to_ascii_lowercase().as_str())
}

pub fn smb_fs_operator_options(config: &RemoteConfig) -> Result<Vec<(String, String)>> {
    let root = ensure_smb_mount(config)?;
    Ok(vec![(
        "root".to_string(),
        root.to_string_lossy().into_owned(),
    )])
}

pub fn unmount_smb(config: &RemoteConfig) -> Result<bool> {
    let share = parse_smb_share(config)?;
    unmount_smb_for_platform(config, &share)
}

fn ensure_smb_mount(config: &RemoteConfig) -> Result<PathBuf> {
    let share = parse_smb_share(config)?;
    ensure_smb_mount_for_platform(config, &share)
}

fn ensure_smb_mount_for_platform(config: &RemoteConfig, share: &SmbShare) -> Result<PathBuf> {
    ensure_linux_gvfs_mount(config, share)
}

fn unmount_smb_for_platform(config: &RemoteConfig, share: &SmbShare) -> Result<bool> {
    if !is_owned_smb_mount(&config.id) {
        return Ok(false);
    }

    if find_linux_gvfs_mount(share).is_none() {
        forget_owned_smb_mount(&config.id);
        return Ok(false);
    }

    let uri = smb_uri(share, "smb", true)?;
    let output = Command::new("gio")
        .arg("mount")
        .arg("-u")
        .arg(&uri)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| {
            Error::new(
                ErrorKind::RemoteFailed,
                format!("Unable to start gio to unmount the SMB share: {error}"),
            )
            .at(remote_config_path(config))
        })?;

    for _ in 0..20 {
        if find_linux_gvfs_mount(share).is_none() {
            forget_owned_smb_mount(&config.id);
            return Ok(true);
        }

        thread::sleep(Duration::from_millis(150));
    }

    if output.status.success() && find_linux_gvfs_mount(share).is_none() {
        forget_owned_smb_mount(&config.id);
        return Ok(true);
    }

    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let detail = if !stderr.is_empty() { stderr } else { stdout };

    Err(Error::new(
        ErrorKind::RemoteFailed,
        if detail.is_empty() {
            "Unable to unmount SMB share.".to_string()
        } else {
            format!("Unable to unmount SMB share: {detail}")
        },
    )
    .at(remote_config_path(config)))
}

fn ensure_linux_gvfs_mount(config: &RemoteConfig, share: &SmbShare) -> Result<PathBuf> {
    if let Some(path) = find_linux_gvfs_mount(share) {
        return Ok(join_smb_root(path, &share.root));
    }

    let uri = smb_uri(share, "smb", true)?;
    if let Err(failure) = gio_mount::mount(&uri, &share.login()) {
        // Another program may have mounted the share in the meantime.
        if let Some(path) = find_linux_gvfs_mount(share) {
            gio_mount::settle(&path);
            return Ok(join_smb_root(path, &share.root));
        }
        return Err(mount_error(share, failure).at(remote_config_path(config)));
    }

    for _ in 0..20 {
        if let Some(path) = find_linux_gvfs_mount(share) {
            mark_owned_smb_mount(&config.id);
            gio_mount::settle(&path);
            return Ok(join_smb_root(path, &share.root));
        }

        thread::sleep(Duration::from_millis(150));
    }

    let message = if !gvfs_root().is_dir() {
        "SMB share mounted through GIO, but the GVFS FUSE mount is not available. Install/enable gvfs-fuse so Phyle can access the mounted share as a local path."
    } else {
        "SMB share mounted through GIO, but Phyle could not resolve its GVFS mount path."
    };

    Err(Error::new(ErrorKind::RemoteFailed, message).at(remote_config_path(config)))
}

/// Words a failed mount for the person connecting.
fn mount_error(share: &SmbShare, failure: MountFailure) -> Error {
    let server = &share.server;
    let place = format!("share “{}” on {server}", share.share);
    let who = share.username.as_deref().unwrap_or("your account");
    let (kind, message) = match failure {
        MountFailure::LoginRefused => (
            ErrorKind::RemoteLoginRefused,
            format!(
                "{server} refused the login for {who} on share “{}”. Either the password or domain is wrong, or {who} has no access to this share.",
                share.share
            ),
        ),
        MountFailure::PasswordNeeded => (
            ErrorKind::RemoteLoginRefused,
            format!("The {place} asks for a password. Add one to this connection."),
        ),
        MountFailure::NotFound => (
            ErrorKind::RemoteConfig,
            format!("{server} has no share named “{}”.", share.share),
        ),
        MountFailure::Unreachable(reason) => (
            ErrorKind::RemoteUnreachable,
            format!("Couldn't reach {server} ({reason})."),
        ),
        MountFailure::TimedOut => (
            ErrorKind::RemoteUnreachable,
            format!(
                "{server} didn't answer within {} seconds.",
                gio_mount::MOUNT_LIMIT.as_secs()
            ),
        ),
        MountFailure::Question(question) => (
            ErrorKind::RemoteFailed,
            format!("Mounting the {place} stopped at a question Phyle can't answer: {question}"),
        ),
        MountFailure::LoginUnsendable => (
            ErrorKind::RemoteConfig,
            "The username, domain or password is longer than 254 bytes or has a line break, which gio can't pass on.".to_string(),
        ),
        MountFailure::NotStarted(reason) => (
            ErrorKind::RemoteFailed,
            format!("Couldn't start gio to mount the {place}: {reason}"),
        ),
        MountFailure::Failed(message) if message.ends_with("Invalid argument") => (
            ErrorKind::RemoteUnreachable,
            format!("Couldn't connect to {server}. Check the server name. (gvfs said: {message})"),
        ),
        MountFailure::Failed(message) => (
            ErrorKind::RemoteFailed,
            format!("Couldn't mount the {place}: {message}"),
        ),
    };

    Error::new(kind, message)
}

fn find_linux_gvfs_mount(share: &SmbShare) -> Option<PathBuf> {
    let gvfs_root = gvfs_root();
    let entries = std::fs::read_dir(gvfs_root).ok()?;
    let server = share.server.to_ascii_lowercase();
    let share_name = share.share.to_ascii_lowercase();

    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(fields) = name.strip_prefix("smb-share:") else {
            continue;
        };
        let fields = parse_gvfs_fields(fields);
        let mounted_server = fields
            .get("server")
            .map(|value| value.to_ascii_lowercase())
            .unwrap_or_default();
        let mounted_share = fields
            .get("share")
            .map(|value| value.to_ascii_lowercase())
            .unwrap_or_default();

        if mounted_server == server && mounted_share == share_name {
            return Some(path);
        }
    }

    None
}

fn parse_gvfs_fields(value: &str) -> HashMap<String, String> {
    value
        .split(',')
        .filter_map(|part| {
            let (key, value) = part.split_once('=')?;
            Some((key.to_string(), percent_decode_lossy(value)))
        })
        .collect()
}

fn gvfs_root() -> PathBuf {
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        return PathBuf::from(runtime_dir).join("gvfs");
    }

    PathBuf::from(format!("/run/user/{}", unsafe { libc::geteuid() })).join("gvfs")
}

fn owned_smb_mounts() -> &'static Mutex<HashSet<String>> {
    OWNED_SMB_MOUNTS.get_or_init(|| Mutex::new(HashSet::new()))
}

fn mark_owned_smb_mount(id: &str) {
    if let Ok(mut mounts) = owned_smb_mounts().lock() {
        mounts.insert(id.to_string());
    }
}

fn forget_owned_smb_mount(id: &str) {
    if let Ok(mut mounts) = owned_smb_mounts().lock() {
        mounts.remove(id);
    }
}

fn is_owned_smb_mount(id: &str) -> bool {
    owned_smb_mounts()
        .lock()
        .map(|mounts| mounts.contains(id))
        .unwrap_or(false)
}

fn parse_smb_share(config: &RemoteConfig) -> Result<SmbShare> {
    if !is_smb_scheme(&config.scheme) {
        return Err(Error::new(
            ErrorKind::RemoteConfig,
            "Remote volume is not an SMB/CIFS volume.",
        )
        .at(remote_config_path(config)));
    }

    let endpoint = config
        .options
        .get("endpoint")
        .or_else(|| config.options.get("url"))
        .or_else(|| config.options.get("share"))
        .map(|value| value.trim())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            Error::new(
                ErrorKind::RemoteConfig,
                "SMB/CIFS volumes require a share URL such as smb://server/share.",
            )
            .at(remote_config_path(config))
        })?;
    let url = parse_smb_endpoint(endpoint, config)?;
    let server = url.host_str().map(str::to_string).ok_or_else(|| {
        Error::new(
            ErrorKind::RemoteConfig,
            "SMB/CIFS share URL must include a server name.",
        )
        .at(endpoint.to_string())
    })?;
    let mut segments = url
        .path_segments()
        .map(|segments| {
            segments
                .filter(|segment| !segment.is_empty())
                .map(percent_decode_lossy)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    if segments.is_empty() {
        return Err(Error::new(
            ErrorKind::RemoteConfig,
            "SMB/CIFS share URL must include a share name, for example smb://server/share.",
        )
        .at(endpoint.to_string()));
    }

    let share = segments.remove(0);
    let endpoint_root = normalize_remoteish_path(&segments.join("/"));
    let config_root = config
        .root
        .as_deref()
        .map(normalize_remoteish_path)
        .unwrap_or_default();
    let root = join_remoteish_paths(&endpoint_root, &config_root);
    let username = option_value(&config.options, "username")
        .or_else(|| option_value(&config.options, "user"))
        .or_else(|| {
            let username = percent_decode_lossy(url.username()).trim().to_string();
            (!username.is_empty()).then_some(username)
        });
    let password = option_value(&config.options, "password")
        .or_else(|| url.password().map(percent_decode_lossy));
    let domain = option_value(&config.options, "domain")
        .or_else(|| option_value(&config.options, "workgroup"));

    Ok(SmbShare {
        server,
        port: url.port(),
        share,
        root,
        username,
        password,
        domain,
    })
}

fn parse_smb_endpoint(endpoint: &str, config: &RemoteConfig) -> Result<Url> {
    let normalized = if endpoint.starts_with("//") {
        format!("smb:{endpoint}")
    } else if endpoint.contains("://") {
        endpoint.to_string()
    } else {
        format!("smb://{endpoint}")
    };
    let normalized = normalized.replace(' ', "%20");
    let url = Url::parse(&normalized).map_err(|error| {
        Error::new(
            ErrorKind::RemoteConfig,
            format!("Invalid SMB/CIFS share URL: {error}"),
        )
        .at(endpoint.to_string())
    })?;

    if !is_smb_scheme(url.scheme()) {
        return Err(Error::new(
            ErrorKind::RemoteConfig,
            "SMB/CIFS share URL must start with smb:// or cifs://.",
        )
        .at(endpoint.to_string()));
    }

    if !is_smb_scheme(&config.scheme) {
        return Err(Error::new(
            ErrorKind::RemoteConfig,
            "Remote volume is not configured as SMB/CIFS.",
        )
        .at(remote_config_path(config)));
    }

    Ok(url)
}

fn option_value(options: &HashMap<String, String>, key: &str) -> Option<String> {
    options
        .get(key)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

/// Builds the share's URI with the login's user and domain but never its
/// password: GVFS ignores a password in a URI, and the password is passed to
/// gio's prompt instead.
fn smb_uri(share: &SmbShare, scheme: &str, include_port: bool) -> Result<String> {
    let authority = smb_authority(share, include_port);
    let path = uri_encode_component(&share.share);

    if scheme.is_empty() {
        Ok(format!("//{authority}/{path}"))
    } else {
        Ok(format!("{scheme}://{authority}/{path}"))
    }
}

fn smb_authority(share: &SmbShare, include_port: bool) -> String {
    let mut authority = String::new();

    if let Some(username) = share.username.as_deref().filter(|value| !value.is_empty()) {
        let user = if let Some(domain) = share.domain.as_deref().filter(|value| !value.is_empty()) {
            format!("{domain};{username}")
        } else {
            username.to_string()
        };

        authority.push_str(&uri_encode_userinfo(&user));
        authority.push('@');
    }

    authority.push_str(&host_for_uri(&share.server));

    if include_port {
        if let Some(port) = share.port {
            authority.push(':');
            authority.push_str(&port.to_string());
        }
    }

    authority
}

fn host_for_uri(host: &str) -> String {
    if host.contains(':') && !host.starts_with('[') && !host.ends_with(']') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}

fn join_smb_root(mount_root: PathBuf, root: &str) -> PathBuf {
    if root.is_empty() {
        mount_root
    } else {
        root.split('/')
            .fold(mount_root, |path, segment| path.join(segment))
    }
}

fn remote_config_path(config: &RemoteConfig) -> String {
    format!("remote://{}/", config.id)
}

fn normalize_remoteish_path(path: &str) -> String {
    path.trim()
        .trim_start_matches('/')
        .trim_end_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn join_remoteish_paths(left: &str, right: &str) -> String {
    match (left.is_empty(), right.is_empty()) {
        (true, true) => String::new(),
        (true, false) => right.to_string(),
        (false, true) => left.to_string(),
        (false, false) => format!("{left}/{right}"),
    }
}

fn uri_encode_component(value: &str) -> String {
    percent_encode(value, false)
}

fn uri_encode_userinfo(value: &str) -> String {
    percent_encode(value, true)
}

fn percent_encode(value: &str, encode_slash: bool) -> String {
    let mut result = String::new();

    for byte in value.bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'.' | b'_' | b'~')
            || (!encode_slash && byte == b'/');

        if keep {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{byte:02X}"));
        }
    }

    result
}

fn percent_decode_lossy(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_value(bytes[index + 1]), hex_value(bytes[index + 2]))
            {
                decoded.push((hi << 4) | lo);
                index += 3;
                continue;
            }
        }

        decoded.push(bytes[index]);
        index += 1;
    }

    String::from_utf8_lossy(&decoded).into_owned()
}

fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn smb_config(endpoint: &str, root: Option<&str>) -> RemoteConfig {
        RemoteConfig {
            id: "share".to_string(),
            name: "Share".to_string(),
            scheme: "smb".to_string(),
            root: root.map(str::to_string),
            options: HashMap::from([
                ("endpoint".to_string(), endpoint.to_string()),
                ("username".to_string(), "sam".to_string()),
                ("password".to_string(), "secret value".to_string()),
                ("domain".to_string(), "WORKGROUP".to_string()),
            ]),
        }
    }

    #[test]
    fn parses_smb_endpoint_and_roots() {
        let share = parse_smb_share(&smb_config(
            "smb://fileserver/Projects/Design%20Docs",
            Some("/Phyle/"),
        ))
        .expect("SMB endpoint should parse");

        assert_eq!(share.server, "fileserver");
        assert_eq!(share.share, "Projects");
        assert_eq!(share.root, "Design Docs/Phyle");
        assert_eq!(share.username.as_deref(), Some("sam"));
        assert_eq!(share.password.as_deref(), Some("secret value"));
        assert_eq!(share.domain.as_deref(), Some("WORKGROUP"));
    }

    #[test]
    fn mount_uris_carry_the_user_and_domain_but_never_the_password() {
        let share = parse_smb_share(&smb_config("cifs://nas.local/Team Share", None))
            .expect("SMB endpoint should parse");

        assert_eq!(
            smb_uri(&share, "smb", true).expect("URI should build"),
            "smb://WORKGROUP%3Bsam@nas.local/Team%20Share"
        );
        assert_eq!(
            smb_uri(&share, "", false).expect("UNC-style URI should build"),
            "//WORKGROUP%3Bsam@nas.local/Team%20Share"
        );
        assert_eq!(share.login().password.as_deref(), Some("secret value"));
    }

    #[test]
    fn mount_failures_name_the_server_share_and_user() {
        let share = parse_smb_share(&smb_config("smb://10.0.0.20/media", None))
            .expect("SMB endpoint should parse");
        let refused = mount_error(&share, MountFailure::LoginRefused);
        let missing = mount_error(&share, MountFailure::NotFound);
        let unreachable = mount_error(
            &share,
            MountFailure::Unreachable("No route to host".to_string()),
        );
        let bad_name = mount_error(
            &share,
            MountFailure::Failed("Failed to mount Windows share: Invalid argument".to_string()),
        );

        assert_eq!(refused.kind, ErrorKind::RemoteLoginRefused);
        assert_eq!(
            refused.message,
            "10.0.0.20 refused the login for sam on share “media”. Either the password or domain is wrong, or sam has no access to this share."
        );
        assert_eq!(missing.kind, ErrorKind::RemoteConfig);
        assert_eq!(missing.message, "10.0.0.20 has no share named “media”.");
        assert_eq!(unreachable.kind, ErrorKind::RemoteUnreachable);
        assert_eq!(
            unreachable.message,
            "Couldn't reach 10.0.0.20 (No route to host)."
        );
        assert_eq!(bad_name.kind, ErrorKind::RemoteUnreachable);
    }

    #[test]
    fn accepts_unc_style_endpoints() {
        let share =
            parse_smb_share(&smb_config("//nas.local/archive", None)).expect("UNC should parse");

        assert_eq!(share.server, "nas.local");
        assert_eq!(share.share, "archive");
    }

    #[test]
    fn decodes_gvfs_mount_fields() {
        let fields = parse_gvfs_fields("server=nas.local,share=Team%20Share,user=sam");

        assert_eq!(fields.get("server").map(String::as_str), Some("nas.local"));
        assert_eq!(fields.get("share").map(String::as_str), Some("Team Share"));
        assert_eq!(fields.get("user").map(String::as_str), Some("sam"));
    }
}
