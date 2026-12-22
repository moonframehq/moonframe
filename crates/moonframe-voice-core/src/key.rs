//! An API key, kept redacted in memory and in logs.

use {
    secrecy::{ExposeSecret, SecretString},
    serde::{Deserialize, Deserializer, Serialize, Serializer},
    std::fmt,
};

/// The longest key accepted.
const MAX_KEY: usize = 1024;

/// A provider's API key. `Debug` never shows it; it serializes in the clear,
/// for the app's own store of accounts.
#[derive(Clone, Default)]
pub struct ApiKey(SecretString);

impl ApiKey {
    pub fn new(key: impl Into<String>) -> Self {
        Self(SecretString::from(key.into()))
    }

    /// The key, for the header a request puts it in.
    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }

    pub fn is_empty(&self) -> bool {
        self.expose().is_empty()
    }

    /// Whether it could be a key: printable ASCII, not too long, and not
    /// empty.
    pub fn valid(&self) -> bool {
        let key = self.expose();
        !key.is_empty() && key.len() <= MAX_KEY && key.bytes().all(|byte| byte.is_ascii_graphic())
    }

    /// Whether it is empty, or [`valid`](Self::valid): what a service that
    /// may need no key accepts.
    pub fn valid_or_empty(&self) -> bool {
        self.is_empty() || self.valid()
    }
}

impl From<SecretString> for ApiKey {
    fn from(key: SecretString) -> Self {
        Self(key)
    }
}

impl From<&str> for ApiKey {
    fn from(key: &str) -> Self {
        Self::new(key)
    }
}

impl From<String> for ApiKey {
    fn from(key: String) -> Self {
        Self::new(key)
    }
}

impl PartialEq for ApiKey {
    fn eq(&self, other: &Self) -> bool {
        self.expose() == other.expose()
    }
}

impl Eq for ApiKey {}

impl fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.is_empty() {
            "ApiKey(none)"
        } else {
            "ApiKey(redacted)"
        })
    }
}

impl Serialize for ApiKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.expose())
    }
}

impl<'de> Deserialize<'de> for ApiKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}
