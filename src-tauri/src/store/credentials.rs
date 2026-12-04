use crate::fs::models::{FsError, FsResult};

const REMOTE_CREDENTIAL_SERVICE: &str = "xyz.lab118.phyle.connections.v1";

pub(super) trait RemoteCredentialStore: Send + Sync {
    fn store(&self, reference: &str, secret: &str) -> FsResult<()>;
    fn load(&self, reference: &str) -> FsResult<Option<String>>;
    fn delete(&self, reference: &str) -> FsResult<()>;
}

#[derive(Debug, Default)]
pub(super) struct OsRemoteCredentialStore;

impl OsRemoteCredentialStore {
    fn entry(reference: &str) -> FsResult<keyring::Entry> {
        keyring::Entry::new(REMOTE_CREDENTIAL_SERVICE, reference).map_err(|error| {
            credential_error(
                "Unable to access the operating system credential store",
                error,
            )
        })
    }
}

impl RemoteCredentialStore for OsRemoteCredentialStore {
    fn store(&self, reference: &str, secret: &str) -> FsResult<()> {
        Self::entry(reference)?
            .set_password(secret)
            .map_err(|error| {
                credential_error(
                    "Unable to save remote credentials in the operating system credential store",
                    error,
                )
            })
    }

    fn load(&self, reference: &str) -> FsResult<Option<String>> {
        match Self::entry(reference)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(credential_error(
                "Unable to read remote credentials from the operating system credential store",
                error,
            )),
        }
    }

    fn delete(&self, reference: &str) -> FsResult<()> {
        match Self::entry(reference)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(credential_error(
                "Unable to remove remote credentials from the operating system credential store",
                error,
            )),
        }
    }
}

fn credential_error(action: &str, error: keyring::Error) -> FsError {
    FsError::new(
        "credential_store_unavailable",
        format!("{action}: {error}"),
        None,
    )
}
