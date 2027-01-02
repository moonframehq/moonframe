//! What outlives a launch: the bot's token, who may write to it, and the chat
//! they are in. One record in the `secrets` capability: the Keychain in a
//! signed macOS app, a private file in a development build.

use {
    moonframe_providers::Handle,
    secrecy::{ExposeSecret as _, SecretString},
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
};

const NAME: &str = "telegram";
/// The longest name shown: anyone may pick theirs.
const MAX_NAME: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Bot {
    pub(super) username: String,
}

impl Bot {
    /// The bot `getMe` tells of.
    pub(super) fn read(me: &Value) -> Option<Self> {
        let username = me["username"].as_str()?;
        // It goes in the link that pairs.
        let safe = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
        (me["is_bot"] == true && !username.is_empty() && username.bytes().all(safe)).then(|| Self {
            username: username.to_owned(),
        })
    }
}

/// An account on Telegram: its number stays, its names may change.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Person {
    pub(super) id: i64,
    pub(super) name: String,
    pub(super) username: Option<String>,
}

impl Person {
    /// Who wrote `message` to the bot, in the chat of the two alone.
    pub(super) fn who_wrote(message: &Value) -> Option<Self> {
        let (from, chat) = (&message["from"], &message["chat"]);
        let id = from["id"].as_i64()?;
        if chat["type"] != "private" || chat["id"].as_i64() != Some(id) || from["is_bot"] != false {
            return None;
        }
        let names = [&from["first_name"], &from["last_name"]];
        let names: Vec<&str> = names.into_iter().filter_map(Value::as_str).collect();
        Some(Self {
            id,
            name: one_line(&names.join(" ")),
            username: from["username"].as_str().map(one_line),
        })
    }
}

fn one_line(text: &str) -> String {
    let line: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    line.trim().to_owned()
}

#[derive(Default)]
pub(super) struct Record {
    pub(super) token: Option<SecretString>,
    pub(super) bot: Option<Bot>,
    /// Who may write.
    pub(super) person: Option<Person>,
    pub(super) on: bool,
    /// When it was last turned on again (Unix seconds): what was written before
    /// is not acted on.
    pub(super) since: u64,
    /// The chat they are in.
    pub(super) chat: Option<String>,
    /// They wait for an answer.
    pub(super) busy: bool,
}

/// Where the record is.
pub(super) trait Keep: Send {
    fn load(&self) -> Result<Option<SecretString>, String>;
    /// None deletes it.
    fn save(&self, record: Option<&SecretString>) -> Result<(), String>;
}

/// The provider's own secrets.
pub(super) struct Secrets(pub(super) Handle);

impl Keep for Secrets {
    fn load(&self) -> Result<Option<SecretString>, String> {
        let answer = (self.0).host_call("secrets", "get", &json!({ "name": NAME }).to_string())?;
        let answer: Value =
            serde_json::from_str(&answer).map_err(|_| "secrets: no answer".to_owned())?;
        Ok(answer["value"]
            .as_str()
            .map(|text| SecretString::from(text.to_owned())))
    }

    fn save(&self, record: Option<&SecretString>) -> Result<(), String> {
        let (method, args) = match record {
            Some(record) => (
                "set",
                json!({ "name": NAME, "value": record.expose_secret() }),
            ),
            None => ("delete", json!({ "name": NAME })),
        };
        self.0
            .host_call("secrets", method, &args.to_string())
            .map(drop)
    }
}

impl Record {
    pub(super) fn load(keep: &dyn Keep) -> Result<Self, String> {
        let Some(kept) = keep.load()? else {
            return Ok(Self::default());
        };
        let mut kept: Value = serde_json::from_str(kept.expose_secret())
            .map_err(|_| "The saved Telegram bot can't be read.".to_owned())?;
        let token = kept["token"].as_str().map(str::to_owned);
        Ok(Self {
            token: token.map(SecretString::from),
            bot: serde_json::from_value(kept["bot"].take()).unwrap_or_default(),
            person: serde_json::from_value(kept["person"].take()).unwrap_or_default(),
            on: kept["on"] != false,
            since: kept["since"].as_u64().unwrap_or_default(),
            chat: kept["chat"].as_str().map(str::to_owned),
            busy: kept["busy"] == true,
        })
    }

    pub(super) fn save(&self, keep: &dyn Keep) -> Result<(), String> {
        let Some(token) = &self.token else {
            return keep.save(None);
        };
        let record = json!({
            "token": token.expose_secret(), "bot": self.bot, "person": self.person,
            "on": self.on, "since": self.since, "chat": self.chat, "busy": self.busy,
        });
        keep.save(Some(&SecretString::from(record.to_string())))
    }
}
