//! The services an account can be at: where each one's requests may go, how
//! it is signed in to, and which requests change something.
//!
//! A new service is an entry in [`ALL`]. Its `need` must call a request a
//! change unless it knows better: an unknown one asks the user.

use serde_json::{Value, json};

/// How a token travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sends {
    // keep-sorted start
    Bearer,
    /// `x-api-key`, with the API version Anthropic asks for.
    XApiKey,
    // keep-sorted end
}

/// What a request takes of the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    // keep-sorted start
    /// A yes for this very request, which would do this.
    Change(String),
    /// The party may use the account.
    Read,
    // keep-sorted end
}

/// A request to a service, as a party asked for it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Call {
    pub(crate) post: bool,
    pub(crate) path: String,
    pub(crate) body: Option<Value>,
}

pub(crate) struct Service {
    pub(crate) id: &'static str,
    pub(crate) name: &'static str,
    pub(crate) icon: &'static str,
    pub(crate) about: &'static str,
    /// What allowing a party means, for the user deciding.
    pub(crate) access: &'static str,
    /// `https://` and the host; every request goes there.
    pub(crate) origin: &'static str,
    pub(crate) sends: Sends,
    /// The requests it takes: whether a POST, and the exact path.
    paths: &'static [(bool, &'static str)],
    /// Where a token is made, and what to say on the way there.
    help: (&'static str, &'static str),
    hint: &'static str,
    /// The request that shows a token works.
    pub(crate) check: &'static str,
    /// Whose account it is, in that request's answer.
    login: fn(&Value) -> Option<String>,
    need: fn(&Call) -> Result<Need, String>,
    /// How to use it, for an agent.
    pub(crate) guide: &'static str,
}

pub(crate) const ALL: &[Service] = &[
    // keep-sorted start
    ANTHROPIC, FASTMAIL,
    // keep-sorted end
];

const ANTHROPIC: Service = Service {
    id: "anthropic",
    name: "Anthropic",
    icon: "brand-anthropic",
    about: "Let windows ask Claude on your own API key",
    access: "It can ask Claude on your API key. Each request costs you money, and it won't ask again.",
    origin: "https://api.anthropic.com",
    sends: Sends::XApiKey,
    paths: &[
        (false, "/v1/models"),
        (true, "/v1/messages"),
        (true, "/v1/messages/count_tokens"),
    ],
    help: ("Get a key", "https://console.anthropic.com/settings/keys"),
    hint: "sk-ant-…",
    check: "/v1/models",
    login: |_| None,
    need: |call| {
        if call
            .body
            .as_ref()
            .is_some_and(|body| body["stream"] == true)
        {
            return Err("answers come whole here: leave out `stream`".to_owned());
        }
        Ok(Need::Read)
    },
    guide: "Anthropic's API. GET /v1/models lists models; POST /v1/messages asks one, with body { model, max_tokens, messages }. No `stream`. Each request costs the user money.",
};

const FASTMAIL: Service = Service {
    id: "fastmail",
    name: "Fastmail",
    icon: "mail",
    about: "Let windows read your mail, and send once you approve",
    access: "It can read what your Fastmail token gives access to: mail, and contacts or calendars if you ticked them. Before it sends or changes anything, you are asked.",
    origin: "https://api.fastmail.com",
    sends: Sends::Bearer,
    paths: &[(false, "/jmap/session"), (true, "/jmap/api/")],
    help: (
        "Make a token",
        "https://app.fastmail.com/settings/security/tokens",
    ),
    hint: "fmu1-…",
    check: "/jmap/session",
    login: |session| session["username"].as_str().map(str::to_owned),
    need: |call| match (&call.body, call.post) {
        (Some(body), true) => jmap(body),
        (None, true) => Err("needs a `body` with `using` and `methodCalls`".to_owned()),
        (_, false) => Ok(Need::Read),
    },
    guide: "Fastmail over JMAP (RFC 8620, 8621). First GET /jmap/session: its `primaryAccounts` has the `accountId` every call takes. Then POST /jmap/api/ with body { using: [\"urn:ietf:params:jmap:core\", \"urn:ietf:params:jmap:mail\"], methodCalls: [[\"Email/query\", { accountId, sort: [{ property: \"receivedAt\", isAscending: false }], limit: 20 }, \"a\"], [\"Email/get\", { accountId, \"#ids\": { resultOf: \"a\", name: \"Email/query\", path: \"/ids\" }, properties: [\"subject\", \"from\", \"receivedAt\", \"preview\"] }, \"b\"]] }. Ask for few properties and items. Any `/set` asks the user first and shows them the request: to send mail, create it with Email/set and submit it with EmailSubmission/set (`emailId`: \"#…\") in one request, so they read what goes out.",
};

/// The JMAP verbs that only read.
const READS: &[&str] = &["changes", "echo", "get", "parse", "query", "queryChanges"];

/// What a JMAP request does, by the names of its method calls.
fn jmap(body: &Value) -> Result<Need, String> {
    let calls = body["methodCalls"]
        .as_array()
        .filter(|calls| !calls.is_empty())
        .ok_or("`body.methodCalls` is a list of [name, arguments, id]")?;
    let mut does: Vec<String> = Vec::new();
    for call in calls {
        let name = call[0]
            .as_str()
            .ok_or("each of `body.methodCalls` starts with its method's name")?;
        let (kind, verb) = name.split_once('/').unwrap_or((name, ""));
        if READS.contains(&verb) {
            continue;
        }
        let what = match kind {
            "EmailSubmission" => "send mail".to_owned(),
            "Email" => "write, move or delete mail".to_owned(),
            "Mailbox" => "change your folders".to_owned(),
            "VacationResponse" => "change your automatic reply".to_owned(),
            "Identity" => "change who you send mail as".to_owned(),
            // The service has the last word on whether it exists.
            _ => format!("run {}", name.chars().take(40).collect::<String>()),
        };
        if !does.contains(&what) {
            does.push(what);
        }
    }
    Ok(if does.is_empty() {
        Need::Read
    } else {
        Need::Change(does.join(" and "))
    })
}

pub(crate) fn find(id: &str) -> Option<&'static Service> {
    ALL.iter().find(|service| service.id == id)
}

impl Service {
    /// What `call` takes, or why it can't be made.
    pub(crate) fn need(&self, call: &Call) -> Result<Need, String> {
        if !self.paths.contains(&(call.post, call.path.as_str())) {
            let paths: Vec<String> = self
                .paths
                .iter()
                .map(|(post, path)| {
                    format!(
                        "{} {path}",
                        if *post {
                            "POST"
                        } else {
                            "GET"
                        }
                    )
                })
                .collect();
            return Err(format!("{} takes only {}", self.name, paths.join(", ")));
        }
        (self.need)(call)
    }

    pub(crate) fn login(&self, answer: &Value) -> Option<String> {
        (self.login)(answer).map(|login| {
            login
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect()
        })
    }

    /// The ways in, as the `sign-in` component takes them.
    pub(crate) fn methods(&self) -> Value {
        json!([{
            "kind": "token",
            "placeholder": self.hint,
            "help": { "label": self.help.0, "url": self.help.1 },
        }])
    }
}
