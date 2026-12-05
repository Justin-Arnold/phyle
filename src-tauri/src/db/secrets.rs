//! Spotting secrets: option keys that name one, URLs that carry one, and
//! text or JSON that looks like a credential. Remotes move such values to
//! the keyring; the journal refuses them.

use serde_json::Value;

/// Words that make a key secret wherever they appear in it, even inside
/// another word.
const SECRET_WORDS: [&str; 4] = ["password", "passphrase", "token", "secret"];

/// Keys that are secret as they are, spelt lowercase with `_` separators.
const SECRET_KEYS: [&str; 5] = [
    "key",
    "authorization",
    "auth_header",
    "server_side_encryption_customer_key_md5",
    "sig",
];

/// Keys that are secret as they are, spelt with letters and digits only.
const SECRET_BARE_KEYS: [&str; 4] = ["apikey", "applicationkey", "privatekey", "tempurlkey"];

/// Keys that name a credential in a journal entry, besides the secret ones,
/// spelt with letters and digits only.
const CREDENTIAL_BARE_KEYS: [&str; 9] = [
    "auth",
    "authentication",
    "bearer",
    "cookie",
    "cookies",
    "header",
    "headers",
    "httpheaders",
    "setcookie",
];

/// A key in the two spellings the rules compare: lowercase with every other
/// character turned into `_`, and the same with only letters and digits.
struct KeyForms {
    snake: String,
    bare: String,
}

impl KeyForms {
    fn of(key: &str) -> Self {
        let snake = key
            .trim()
            .to_ascii_lowercase()
            .chars()
            .map(|character| {
                if character.is_ascii_alphanumeric() {
                    character
                } else {
                    '_'
                }
            })
            .collect::<String>();
        let bare = snake.replace('_', "");
        Self { snake, bare }
    }

    /// A password, passphrase, token, secret or signature, or a key of any
    /// kind but a public one.
    fn names_secret(&self) -> bool {
        let Self { snake, bare } = self;

        snake.split('_').any(|word| word == "passwd")
            || SECRET_WORDS.iter().any(|word| bare.contains(word))
            || SECRET_KEYS.contains(&snake.as_str())
            || SECRET_BARE_KEYS.contains(&bare.as_str())
            || bare.ends_with("customerkey")
            || snake.contains("private_key")
            || snake.contains("signature")
            || (snake.ends_with("_key") && !snake.ends_with("public_key"))
    }

    /// A secret, or anything about credentials, auth, cookies or headers.
    fn names_credential(&self) -> bool {
        self.names_secret()
            || self.bare.contains("credential")
            || self.bare.contains("authorization")
            || CREDENTIAL_BARE_KEYS.contains(&self.bare.as_str())
    }
}

/// Whether a remote option holds a secret, by its key or by its value.
pub(super) fn is_secret_option(key: &str, value: &str) -> bool {
    KeyForms::of(key).names_secret() || url_has_secret(value)
}

/// Whether `value` is a URL with a password, or with a query key that names
/// a secret.
fn url_has_secret(value: &str) -> bool {
    let Ok(url) = url::Url::parse(value.trim()) else {
        return false;
    };

    url.password().is_some_and(|password| !password.is_empty())
        || url
            .query_pairs()
            .any(|(key, _)| KeyForms::of(&key).names_secret())
}

/// Whether text looks like a credential: a URL carrying a secret, an HTTP
/// `Bearer` or `Basic` value, or a PEM private key.
pub(super) fn is_credential_text(value: &str) -> bool {
    let value = value.trim();
    let lowercase = value.to_ascii_lowercase();

    url_has_secret(value)
        || lowercase.starts_with("bearer ")
        || lowercase.starts_with("basic ")
        || (value.starts_with("-----BEGIN ") && value.contains("PRIVATE KEY-----"))
}

/// Whether any key or string anywhere in `value` is a credential.
pub(super) fn json_has_credentials(value: &Value) -> bool {
    match value {
        Value::Object(fields) => fields.iter().any(|(key, value)| {
            KeyForms::of(key).names_credential() || json_has_credentials(value)
        }),
        Value::Array(items) => items.iter().any(json_has_credentials),
        Value::String(text) => is_credential_text(text),
        _ => false,
    }
}
