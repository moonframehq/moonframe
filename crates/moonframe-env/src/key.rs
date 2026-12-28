//! The private half of the SSH key made for agents. It is made here, kept in
//! the system's keyring and nowhere else, and only ever signs: it is written
//! to no file by the app, which gives it to no program, and in memory only while it is used.

use {
    crate::wire::{Reader, string},
    base64::{Engine as _, engine::general_purpose::STANDARD},
    ed25519_dalek::{Signer as _, SigningKey},
    secrecy::{ExposeSecret as _, SecretString, zeroize::Zeroizing},
};

pub(crate) const KIND: &str = "ssh-ed25519";

/// Cleared from memory as it is dropped.
pub(crate) struct Private(SigningKey);

impl Private {
    pub(crate) fn generate() -> Result<Self, String> {
        let mut seed = Zeroizing::new([0; 32]);
        getrandom::fill(seed.as_mut()).map_err(|error| format!("no randomness: {error}"))?;
        Ok(Self(SigningKey::from_bytes(&seed)))
    }

    /// One the keyring kept, if it is the private half of the key `public`.
    pub(crate) fn from_kept(kept: &SecretString, public: &str) -> Option<Self> {
        let bytes = Zeroizing::new(STANDARD.decode(kept.expose_secret()).ok()?);
        let seed = Zeroizing::new(<[u8; 32]>::try_from(bytes.as_slice()).ok()?);
        let private = Self(SigningKey::from_bytes(&seed));
        (blob_of(public)? == private.blob()).then_some(private)
    }

    /// What the keyring keeps.
    pub(crate) fn to_kept(&self) -> SecretString {
        let seed = Zeroizing::new(self.0.to_bytes());
        SecretString::from(STANDARD.encode(seed.as_slice()))
    }

    /// The public half, as SSH writes it.
    fn blob(&self) -> Vec<u8> {
        let mut blob = Vec::new();
        string(&mut blob, KIND.as_bytes());
        string(&mut blob, self.0.verifying_key().as_bytes());
        blob
    }

    /// The line for a host's `authorized_keys`. It says whose the key is, as
    /// a host should tell it from the user's own.
    pub(crate) fn public(&self) -> String {
        let user = ["USER", "USERNAME"]
            .iter()
            .find_map(|name| std::env::var(name).ok());
        let user = user.unwrap_or_else(|| "me".to_owned());
        let host = sysinfo::System::host_name().unwrap_or_else(|_| "computer".to_owned());
        let plain = |text: String| -> String {
            text.chars()
                .filter(|one| one.is_ascii_alphanumeric() || "._-".contains(*one))
                .collect()
        };
        format!(
            "{KIND} {} agents-of-{}@{}",
            STANDARD.encode(self.blob()),
            plain(user),
            plain(host)
        )
    }

    /// Its signature of `data`, as SSH writes it.
    pub(crate) fn sign(&self, data: &[u8]) -> Vec<u8> {
        let mut signature = Vec::new();
        string(&mut signature, KIND.as_bytes());
        string(&mut signature, &self.0.sign(data).to_bytes());
        signature
    }
}

/// The key in an `authorized_keys` line, as SSH writes it.
pub(crate) fn blob_of(public: &str) -> Option<Vec<u8>> {
    let mut words = public.split(' ');
    if words.next()? != KIND {
        return None;
    }
    let blob = STANDARD.decode(words.next()?).ok()?;
    (Reader(&blob).string()? == KIND.as_bytes()).then_some(blob)
}

/// What the keyring keeps the private half of the key `public` as.
pub(crate) fn name(public: &str) -> Option<String> {
    blob_of(public)?;
    Some(format!("ssh {}", public.split(' ').nth(1)?))
}
