//! Fixed keys for tests, so no test needs a random number generator or
//! `ssh-keygen`.

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::{Cipher, Kdf, LineEnding};
use russh::keys::PrivateKey;

/// An Ed25519 key made from `seed`.
pub fn user(seed: u8) -> PrivateKey {
    PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
}

/// `key` protected by `passphrase`.
pub fn encrypted(key: &PrivateKey, passphrase: &str) -> PrivateKey {
    key.encrypt_with(
        Cipher::Aes256Ctr,
        Kdf::Bcrypt {
            salt: vec![7; 16],
            rounds: 4,
        },
        0x5eed_5eed,
        passphrase,
    )
    .unwrap()
}

/// `key` as an OpenSSH private key file.
pub fn openssh(key: &PrivateKey) -> String {
    key.to_openssh(LineEnding::LF).unwrap().to_string()
}
