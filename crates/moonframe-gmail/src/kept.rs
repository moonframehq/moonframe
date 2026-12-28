//! What outlives a launch: the sign-in, and who may read. One record in the
//! `secrets` capability: the Keychain in a signed macOS app, a private file
//! in a development build.

use {
    moonframe_providers::Handle,
    moonmail_network::{ExposeSecret as _, LoginSecret, SecretString},
    serde_json::{Value, json},
    sha2::{Digest as _, Sha256},
    std::{fmt::Write as _, path::Path},
};

#[derive(Clone, Debug)]
pub(crate) struct SignIn {
    pub email: String,
    pub password: SecretString,
}

impl SignIn {
    pub fn secret(&self) -> LoginSecret {
        LoginSecret {
            bearer: false,
            value: self.password.clone(),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Record {
    pub sign_in: Option<SignIn>,
    /// Agents may read.
    pub allowed: bool,
    /// The user turned that off, so they are not asked again.
    pub off: bool,
}

/// Where the record is.
pub(crate) trait Keep: Send + Sync {
    fn load(&self) -> Result<Option<SecretString>, String>;
    fn save(&self, record: &SecretString) -> Result<(), String>;
}

/// The provider's own secrets.
pub(crate) struct Secrets {
    host: Handle,
    name: String,
}

impl Secrets {
    /// The record of the mail in `root`. The app keeps one entry for a
    /// provider's folder, which several apps and profiles may link: each has
    /// a record of its own there, as it has a folder for the mail.
    pub fn new(host: Handle, root: &Path) -> Self {
        Self {
            host,
            name: name(root),
        }
    }
}

pub(crate) fn name(root: &Path) -> String {
    let digest = Sha256::digest(root.as_os_str().as_encoded_bytes());
    let mut name = "gmail-".to_owned();
    for byte in digest.iter().take(16) {
        let _ = write!(name, "{byte:02x}");
    }
    name
}

impl Keep for Secrets {
    fn load(&self) -> Result<Option<SecretString>, String> {
        let args = json!({ "name": self.name }).to_string();
        let answer = self.host.host_call("secrets", "get", &args)?;
        let answer: Value =
            serde_json::from_str(&answer).map_err(|_| "secrets: no answer".to_owned())?;
        Ok(answer["value"].as_str().map(SecretString::from))
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        let args = json!({ "name": self.name, "value": record.expose_secret() });
        self.host
            .host_call("secrets", "set", &args.to_string())
            .map(drop)
    }
}

impl Record {
    pub fn load(keep: &dyn Keep) -> Result<Self, String> {
        let Some(kept) = keep.load()? else {
            return Ok(Self::default());
        };
        let kept: Value = serde_json::from_str(kept.expose_secret())
            .map_err(|_| "the saved sign-in can't be read".to_owned())?;
        let sign_in = match (kept["email"].as_str(), kept["password"].as_str()) {
            (Some(email), Some(password)) => Some(SignIn {
                email: email.to_owned(),
                password: password.into(),
            }),
            _ => None,
        };
        Ok(Self {
            sign_in,
            allowed: kept["allowed"] == true,
            off: kept["off"] == true,
        })
    }

    pub fn save(&self, keep: &dyn Keep) -> Result<(), String> {
        let mut record = json!({ "allowed": self.allowed, "off": self.off });
        if let Some(sign_in) = &self.sign_in {
            record["email"] = json!(sign_in.email);
            record["password"] = json!(sign_in.password.expose_secret());
        }
        keep.save(&SecretString::from(record.to_string()))
    }
}
