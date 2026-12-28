//! What outlives a launch: the tokens, who may use them, and the secret a
//! chat's pass is made with. One record in the `secrets` capability: the
//! Keychain in a signed macOS app, a private file in a development build.

use {
    moonframe_providers::Handle,
    secrecy::{ExposeSecret as _, SecretString},
    serde_json::{Map, Value, json},
    sha2::{Digest as _, Sha256},
    std::collections::{BTreeMap, BTreeSet},
};

const NAME: &str = "accounts";

pub(crate) struct Account {
    pub(crate) token: SecretString,
    pub(crate) login: Option<String>,
}

#[derive(Default)]
pub(crate) struct Record {
    pub(crate) accounts: BTreeMap<String, Account>,
    /// `(party, service)` the user allowed.
    pub(crate) grants: BTreeSet<(String, String)>,
    pub(crate) secret: String,
    /// Whose account each grant is for, by service: it outlives a token that
    /// ran out, so another person signing in is told from the same one.
    pub(crate) logins: BTreeMap<String, String>,
}

/// Where the record is.
pub(crate) trait Keep: Send {
    fn load(&self) -> Result<Option<SecretString>, String>;
    fn save(&self, record: &SecretString) -> Result<(), String>;
}

/// The provider's own secrets.
pub(crate) struct Secrets(pub(crate) Handle);

impl Keep for Secrets {
    fn load(&self) -> Result<Option<SecretString>, String> {
        let answer = self
            .0
            .host_call("secrets", "get", &json!({ "name": NAME }).to_string())?;
        let answer: Value =
            serde_json::from_str(&answer).map_err(|_| "secrets: no answer".to_owned())?;
        Ok(answer["value"]
            .as_str()
            .map(|text| SecretString::from(text.to_owned())))
    }

    fn save(&self, record: &SecretString) -> Result<(), String> {
        let args = json!({ "name": NAME, "value": record.expose_secret() });
        self.0
            .host_call("secrets", "set", &args.to_string())
            .map(drop)
    }
}

impl Record {
    pub(crate) fn load(keep: &dyn Keep) -> Result<Self, String> {
        let mut record = Self::default();
        let Some(kept) = keep.load()? else {
            return Ok(record);
        };
        let kept: Value = serde_json::from_str(kept.expose_secret())
            .map_err(|_| "the saved accounts can't be read".to_owned())?;
        for (id, account) in kept["accounts"].as_object().into_iter().flatten() {
            if let Some(token) = account["token"].as_str() {
                record.accounts.insert(id.clone(), Account {
                    token: SecretString::from(token.to_owned()),
                    login: account["login"].as_str().map(str::to_owned),
                });
            }
        }
        for grant in kept["grants"].as_array().into_iter().flatten() {
            if let (Some(party), Some(service)) = (grant[0].as_str(), grant[1].as_str()) {
                record.grants.insert((party.to_owned(), service.to_owned()));
            }
        }
        for (id, login) in kept["logins"].as_object().into_iter().flatten() {
            if let Some(login) = login.as_str() {
                record.logins.insert(id.clone(), login.to_owned());
            }
        }
        record.secret = kept["secret"].as_str().unwrap_or_default().to_owned();
        Ok(record)
    }

    /// How long what is kept of the account `id` is, in bytes: its token and
    /// whose it is. None where it is signed out.
    pub(crate) fn size(&self, id: &str) -> Option<u64> {
        let account = self.accounts.get(id)?;
        let login = account.login.as_ref().map_or(0, String::len);
        u64::try_from(account.token.expose_secret().len() + login).ok()
    }

    pub(crate) fn save(&self, keep: &dyn Keep) -> Result<(), String> {
        let accounts: Map<String, Value> = self
            .accounts
            .iter()
            .map(|(id, account)| {
                let kept =
                    json!({ "token": account.token.expose_secret(), "login": account.login });
                (id.clone(), kept)
            })
            .collect();
        let record = json!({ "accounts": accounts, "grants": self.grants, "logins": self.logins, "secret": self.secret });
        keep.save(&SecretString::from(record.to_string()))
    }
}

/// What a chat's tools show to speak for the window `party`. It is made
/// from a secret, so an agent can't work out another chat's.
pub(crate) fn pass(secret: &str, party: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(secret.as_bytes());
    digest.update([0]);
    digest.update(party.as_bytes());
    hex(&digest.finalize()[..16])
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
