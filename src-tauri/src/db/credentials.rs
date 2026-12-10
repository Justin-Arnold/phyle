//! Secrets kept in the system keyring under Phyle's service name, each found
//! by the reference a saved remote holds.

use crate::error::{Error, ErrorKind, Result};

/// The keyring service every secret is filed under.
const SERVICE: &str = "xyz.lab118.phyle.connections.v1";

/// Somewhere to keep secrets by reference. Tests use one held in memory.
pub(super) trait SecretStore: Send + Sync {
    fn put(&self, reference: &str, secret: &str) -> Result<()>;
    /// The secret, or `None` if nothing is filed under `reference`.
    fn get(&self, reference: &str) -> Result<Option<String>>;
    /// Removes the secret; one that is already gone is not an error.
    fn remove(&self, reference: &str) -> Result<()>;
}

/// A keyring that holds nothing, for tests that never save a secret.
#[cfg(test)]
pub(super) struct NoKeyring;

#[cfg(test)]
impl SecretStore for NoKeyring {
    fn put(&self, _reference: &str, _secret: &str) -> Result<()> {
        Err(crate::error::Error::new(
            crate::error::ErrorKind::Keyring,
            "Tests keep no secrets.",
        ))
    }

    fn get(&self, _reference: &str) -> Result<Option<String>> {
        Ok(None)
    }

    fn remove(&self, _reference: &str) -> Result<()> {
        Ok(())
    }
}

/// The desktop's own keyring.
#[derive(Debug, Default)]
pub(super) struct SystemKeyring;

impl SystemKeyring {
    fn entry(reference: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, reference).map_err(|error| {
            failed(
                "Unable to access the operating system credential store",
                error,
            )
        })
    }
}

impl SecretStore for SystemKeyring {
    fn put(&self, reference: &str, secret: &str) -> Result<()> {
        Self::entry(reference)?
            .set_password(secret)
            .map_err(|error| {
                failed(
                    "Unable to save remote credentials in the operating system credential store",
                    error,
                )
            })
    }

    fn get(&self, reference: &str) -> Result<Option<String>> {
        match Self::entry(reference)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(failed(
                "Unable to read remote credentials from the operating system credential store",
                error,
            )),
        }
    }

    fn remove(&self, reference: &str) -> Result<()> {
        match Self::entry(reference)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(failed(
                "Unable to remove remote credentials from the operating system credential store",
                error,
            )),
        }
    }
}

/// A keyring failure, worded "{action}: {error}".
fn failed(action: &str, error: keyring::Error) -> Error {
    Error::new(ErrorKind::Keyring, format!("{action}: {error}"))
}
