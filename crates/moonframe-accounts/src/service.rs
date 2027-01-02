//! The services an account can be at: where each one's requests may go, how
//! it is signed in to, and which requests change something.
//!
//! A new service is an entry in [`ALL`]. Its `need` must call a request a
//! change unless it knows better: an unknown one asks the user.

// keep-sorted start
mod gitlab;
mod linear;
// keep-sorted end

use serde_json::{Value, json};

/// How a token travels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sends {
    // keep-sorted start
    Bearer,
    /// `Authorization`, the key alone.
    Key,
    /// `x-api-key`, with the API version Anthropic asks for.
    XApiKey,
    // keep-sorted end
}

/// How a request is made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    // keep-sorted start
    Get,
    Post,
    Put,
    // keep-sorted end
}

impl Method {
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
        }
    }

    pub(crate) fn named(name: &str) -> Option<Self> {
        [Self::Get, Self::Post, Self::Put]
            .into_iter()
            .find(|method| method.name() == name)
    }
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
    pub(crate) method: Method,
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
    /// The requests it takes: how, and the path, where a `*` stands for one
    /// name between slashes ([`fits`]), `#` for a decimal ID, and a trailing
    /// `?` allows a query.
    paths: &'static [(Method, &'static str)],
    /// Where a token is made, and what to say on the way there.
    help: (&'static str, &'static str),
    hint: &'static str,
    /// The request that shows a token works.
    pub(crate) check: &'static str,
    /// What that request sends, as JSON, where it is a POST.
    pub(crate) check_body: Option<&'static str>,
    /// Whose account it is, in that request's answer.
    login: fn(&Value) -> Option<String>,
    need: fn(&Call) -> Result<Need, String>,
    /// Whether the user's click in an app of ours is their yes to a change
    /// (provider.toml's `apps`): only where each can be undone.
    pub(crate) by_click: bool,
    /// How to use it, for an agent.
    pub(crate) guide: &'static str,
}

pub(crate) const ALL: &[Service] = &[
    // keep-sorted start
    ANTHROPIC,
    FASTMAIL,
    GITHUB,
    gitlab::GITLAB,
    linear::LINEAR,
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
        (Method::Get, "/v1/models"),
        (Method::Post, "/v1/messages"),
        (Method::Post, "/v1/messages/count_tokens"),
    ],
    help: ("Get a key", "https://console.anthropic.com/settings/keys"),
    hint: "sk-ant-…",
    check: "/v1/models",
    check_body: None,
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
    by_click: false,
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
    paths: &[(Method::Get, "/jmap/session"), (Method::Post, "/jmap/api/")],
    help: (
        "Make a token",
        "https://app.fastmail.com/settings/security/tokens",
    ),
    hint: "fmu1-…",
    check: "/jmap/session",
    check_body: None,
    login: |session| session["username"].as_str().map(str::to_owned),
    need: |call| match (&call.body, call.method) {
        (_, Method::Get) => Ok(Need::Read),
        (Some(body), _) => jmap(body),
        (None, _) => Err("needs a `body` with `using` and `methodCalls`".to_owned()),
    },
    by_click: false,
    guide: "Fastmail over JMAP (RFC 8620, 8621). First GET /jmap/session: its `primaryAccounts` has the `accountId` every call takes. Then POST /jmap/api/ with body { using: [\"urn:ietf:params:jmap:core\", \"urn:ietf:params:jmap:mail\"], methodCalls: [[\"Email/query\", { accountId, sort: [{ property: \"receivedAt\", isAscending: false }], limit: 20 }, \"a\"], [\"Email/get\", { accountId, \"#ids\": { resultOf: \"a\", name: \"Email/query\", path: \"/ids\" }, properties: [\"subject\", \"from\", \"receivedAt\", \"preview\"] }, \"b\"]] }. Ask for few properties and items. Any `/set` asks the user first and shows them the request: to send mail, create it with Email/set and submit it with EmailSubmission/set (`emailId`: \"#…\") in one request, so they read what goes out.",
};

const GITHUB: Service = Service {
    id: "github",
    name: "GitHub",
    icon: "brand-github",
    about: "Let windows show your pull requests and issues, and merge once you approve",
    access: "It can read what your GitHub token gives access to, private repositories too. Before it merges, reviews or comments, you are asked.",
    origin: "https://api.github.com",
    sends: Sends::Bearer,
    paths: &[
        // keep-sorted start
        (Method::Get, "/issues?"),
        (Method::Get, "/repos/*/*/actions/runs?"),
        (Method::Get, "/repos/*/*/commits/*/check-runs?"),
        (Method::Get, "/repos/*/*/commits/*?"),
        (Method::Get, "/repos/*/*/commits?"),
        (Method::Get, "/repos/*/*/issues/*/comments?"),
        (Method::Get, "/repos/*/*/issues/*?"),
        (Method::Get, "/repos/*/*/issues?"),
        (Method::Get, "/repos/*/*/pulls/*/comments?"),
        (Method::Get, "/repos/*/*/pulls/*/files?"),
        (Method::Get, "/repos/*/*/pulls/*/reviews?"),
        (Method::Get, "/repos/*/*/pulls/*?"),
        (Method::Get, "/repos/*/*/pulls?"),
        (Method::Get, "/repos/*/*/releases?"),
        (Method::Get, "/repos/*/*?"),
        (Method::Get, "/search/issues?"),
        (Method::Get, "/user"),
        (Method::Get, "/user/repos?"),
        // keep-sorted end
        (Method::Post, "/graphql"),
        (Method::Post, "/repos/*/*/issues/*/comments"),
        (Method::Post, "/repos/*/*/pulls/*/reviews"),
        (Method::Put, "/repos/*/*/pulls/*/merge"),
    ],
    help: (
        "Make a token",
        "https://github.com/settings/tokens/new?scopes=repo,read:org&description=Simple",
    ),
    hint: "ghp_…",
    check: "/user",
    check_body: None,
    login: |user| user["login"].as_str().map(str::to_owned),
    need: github,
    by_click: false,
    guide: "GitHub. To read a list or one thing, prefer its REST paths by GET, with what they take after a `?`, percent-encoded: they are cheap to ask often, as GitHub sends an answer again only when it changed. /repos/OWNER/NAME/pulls?state=open&per_page=30, /repos/OWNER/NAME/pulls/NUMBER (with `head.sha`, the `headRefOid` below), its /reviews, /files and /comments, /repos/OWNER/NAME/issues, /repos/OWNER/NAME/commits/SHA/check-runs, /repos/OWNER/NAME/actions/runs, /issues (assigned to the user), /user/repos?sort=pushed. At most 30 a page, more with `page=2`: an answer over 1 MB is refused. /search/issues?q= takes 30 a minute and is sent whole each time. For several kinds of thing in one request, POST /graphql with body { query, variables }: queries only, with every value in `variables`. `search(type: ISSUE, query: $q, first: 50)` finds pull requests and issues (`is:open is:pr review-requested:@me`). Ask for at most 50, and for `statusCheckRollup`, `mergeable` or `mergeStateStatus` of those found in a second request, by `nodes(ids:)`: together they time out. Each of these asks the user first: PUT /repos/OWNER/NAME/pulls/NUMBER/merge with { sha, merge_method }, where `sha` is the `headRefOid` you read, POST /repos/OWNER/NAME/pulls/NUMBER/reviews with { event, body, commit_id }, where an APPROVE needs that same `headRefOid` as `commit_id`, POST /repos/OWNER/NAME/issues/NUMBER/comments with { body }.",
};

/// What a request to GitHub does. A GraphQL mutation names what it changes by
/// opaque ids, which tell the user nothing: changes go by a path that names
/// the repository and the number.
fn github(call: &Call) -> Result<Need, String> {
    let body = call.body.as_ref().unwrap_or(&Value::Null);
    if call.method == Method::Get {
        return Ok(Need::Read);
    }
    if call.path == "/graphql" {
        let query = body["query"].as_str().ok_or("needs a `body.query`")?;
        // Looked for in all of the text, also where it would be harmless:
        // nothing here has to read GraphQL as GitHub does.
        if query.contains("mutation") || query.contains("subscription") {
            return Err("only queries: change things by their own paths, and put the words you search for in `variables`".to_owned());
        }
        return Ok(Need::Read);
    }
    let parts: Vec<&str> = call.path.split('/').collect();
    let &["", "repos", owner, name, _, number, action] = parts.as_slice() else {
        return Err("not a path of GitHub's".to_owned());
    };
    if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("`{number}` is not a number"));
    }
    let on = format!("#{number} of {owner}/{name}");
    // The commit that was read: without it, a yes would also cover what was
    // pushed since.
    let commit = |key: &str| {
        body[key]
            .as_str()
            .filter(|sha| sha.len() == 40 && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .and_then(|sha| sha.get(..7))
            .ok_or_else(|| format!("needs `body.{key}`, the whole `headRefOid` you read"))
    };
    Ok(Need::Change(match (action, body["event"].as_str()) {
        ("merge", _) => format!("merge pull request {on} at commit {}", commit("sha")?),
        ("reviews", Some("APPROVE")) => {
            format!(
                "approve pull request {on} at commit {}",
                commit("commit_id")?
            )
        },
        ("reviews", Some("REQUEST_CHANGES")) => format!("ask for changes on pull request {on}"),
        ("reviews", _) => format!("review pull request {on}"),
        _ => format!("comment on {on}"),
    }))
}

/// Whether `query` can go in an address as it is: anything else has to come
/// percent-encoded.
fn plain(query: &str) -> bool {
    query.len() <= 1000
        && query
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._~%=&+:,@/!*".contains(&byte))
}

/// Whether `path` is one `pattern` stands for. A name holds what an owner's or
/// a repository's may, so none adds a slash, a query or an escape.
fn fits(pattern: &str, path: &str) -> bool {
    let named = |name: &str| {
        !matches!(name, "" | "." | "..")
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    };
    let (mut wanted, mut given) = (pattern.split('/'), path.split('/'));
    loop {
        match (wanted.next(), given.next()) {
            (None, None) => return true,
            (Some("*"), Some(name)) if named(name) => {},
            (Some("#"), Some(id)) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => {},
            (Some(part), Some(name)) if part == name && !matches!(part, "*" | "#") => {},
            _ => return false,
        }
    }
}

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
        let (path, query) = match call.path.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (call.path.as_str(), None),
        };
        let known = self.paths.iter().any(|(method, known)| {
            let (known, queried) = match known.strip_suffix('?') {
                Some(known) => (known, true),
                None => (*known, false),
            };
            *method == call.method && (queried || query.is_none()) && fits(known, path)
        });
        if !known {
            let paths: Vec<String> = self
                .paths
                .iter()
                .map(|(method, path)| format!("{} {path}", method.name()))
                .collect();
            return Err(format!("{} takes only {}", self.name, paths.join(", ")));
        }
        if !query.is_none_or(plain) {
            return Err("percent-encode what comes after the `?`, and keep it short".to_owned());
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
