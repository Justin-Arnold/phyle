//! Logging in to an SMB server, and what its failures mean in Phyle's terms.

use std::time::Duration;

use smb2::types::status::NtStatus;
use smb2::{ClientConfig, ErrorKind as SmbKind, SmbClient};

use super::target::{Login, Target};
use crate::error::{Error, ErrorKind, Result};
use crate::remote::remote_root_uri;

/// How long reaching the server may take.
const CONNECT_LIMIT: Duration = Duration::from_secs(15);

/// How long the server may take to answer one request.
pub const REQUEST_LIMIT: Duration = Duration::from_secs(30);

/// Connects to `target`'s server and logs in.
pub async fn connect(target: &Target) -> Result<SmbClient> {
    let uri = remote_root_uri(&target.remote);
    let (username, password, domain) = match &target.login {
        Login::User { password: None, .. } => {
            return Err(Error::new(
                ErrorKind::RemoteLoginRefused,
                "The saved password for this server isn't available. Unlock your keyring, then try again.",
            )
            .at(uri))
        }
        Login::User {
            user,
            password: Some(password),
            domain,
        } => (user.clone(), password.clone(), domain.clone().unwrap_or_default()),
        Login::Anonymous => (String::new(), String::new(), String::new()),
    };
    let config = ClientConfig {
        addr: target.address(),
        username,
        password,
        domain,
        timeout: CONNECT_LIMIT,
        response_timeout: Some(REQUEST_LIMIT),
        // A lost connection is made again by the provider, which knows which
        // calls are safe to repeat.
        auto_reconnect: false,
        ..ClientConfig::default()
    };
    SmbClient::connect(config)
        .await
        .map_err(|error| login_error(target, &error).at(uri))
}

/// The error for a login that failed.
fn login_error(target: &Target, error: &smb2::Error) -> Error {
    let server = target.address();
    match error.kind() {
        SmbKind::AuthRequired => Error::new(
            ErrorKind::RemoteLoginRefused,
            match &target.login {
                Login::Anonymous => format!("{server} doesn't let anyone in without a user name."),
                Login::User { .. } => format!("{server} refused the user name or password."),
            },
        ),
        SmbKind::GuestSessionRefused => Error::new(
            ErrorKind::RemoteLoginRefused,
            format!("{server} would only let you in as a guest, so Phyle stopped. Check the user name and password."),
        ),
        SmbKind::HostLookupFailed => Error::new(
            ErrorKind::RemoteUnreachable,
            format!("Couldn't find the server {}.", target.host),
        ),
        SmbKind::ConnectionLost => Error::new(
            ErrorKind::RemoteUnreachable,
            format!("Couldn't reach {server}: {error}"),
        ),
        SmbKind::TimedOut => Error::new(
            ErrorKind::TimedOut,
            format!(
                "{server} didn't answer within {} seconds.",
                CONNECT_LIMIT.as_secs()
            ),
        ),
        SmbKind::Unsupported | SmbKind::NegotiateValidationFailed => Error::new(
            ErrorKind::RemoteUnreachable,
            format!("{server} and Phyle have no SMB version or security in common: {error}"),
        ),
        _ => Error::new(
            ErrorKind::RemoteUnreachable,
            format!("The login to {server} failed: {error}"),
        ),
    }
}

/// Whether the connection under a call was lost, rather than the call
/// refused.
pub fn is_lost(error: &smb2::Error) -> bool {
    matches!(
        error.kind(),
        SmbKind::ConnectionLost | SmbKind::SessionExpired
    )
}

/// The error for a call that failed, as `kind` unless the failure says
/// something more precise.
pub fn smb_error(kind: ErrorKind, error: &smb2::Error) -> Error {
    if error.status() == Some(NtStatus::DIRECTORY_NOT_EMPTY) {
        return Error::new(kind, "The folder isn't empty.");
    }
    match error.kind() {
        SmbKind::NotFound => Error::new(kind, "No such file or folder."),
        SmbKind::AccessDenied => Error::new(kind, "Permission denied."),
        SmbKind::AlreadyExists => Error::new(
            ErrorKind::Exists,
            "An item already exists at the destination.",
        ),
        SmbKind::SharingViolation => Error::new(kind, "Another program has it open."),
        SmbKind::DiskFull => Error::new(kind, "The share is full."),
        SmbKind::InvalidName => Error::new(
            ErrorKind::InvalidPath,
            "The server doesn't allow that name.",
        ),
        SmbKind::IsADirectory => Error::new(ErrorKind::NotAFile, "It's a folder, not a file."),
        SmbKind::NotADirectory => Error::new(ErrorKind::NotAFolder, "It's a file, not a folder."),
        SmbKind::Unsupported => {
            Error::new(ErrorKind::Unsupported, "The server doesn't support this.")
        }
        SmbKind::TimedOut => Error::new(
            ErrorKind::TimedOut,
            format!(
                "The server didn't answer for {} seconds.",
                REQUEST_LIMIT.as_secs()
            ),
        ),
        _ if is_lost(error) => Error::new(
            ErrorKind::RemoteUnreachable,
            format!("The connection to the server was lost: {error}"),
        ),
        _ => Error::new(kind, error.to_string()),
    }
}
