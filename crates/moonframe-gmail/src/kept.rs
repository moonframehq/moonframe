//! What outlives a launch: the sign-in, and who may read. One record in the
//! `secrets` capability: the Keychain in a signed macOS app, a private file
//! in a development build.

use {
    moonframe_providers::Handle,
    moonmail_network::{ExposeSecret as _, LoginSecret, SecretString},
    serde_json::{Value, json},
};

const NAME: &str = "gmail";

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
pub(crate) struct Secrets(pub Handle);

impl Keep for Secrets {
    fn load(&self) -> Result<Option<SecretString>, String> {
        let args = json!({ "name": NAME }).to_string();
        let answer = self.0.host_call("secrets", "get", &args)?;
        let answer: Value =
            serde_json::from_str(&answer).map_err(|_| "secrets: no answer".to_owned())?;
        Ok(answer["value"].as_str().map(SecretString::from))
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        let args = json!({ "name": NAME, "value": record.expose_secret() });
        self.0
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
