//! Changes to Sheprd's `mcp.toml` that need no credential, each under its
//! lock, as Sheprd's own Settings > MCP makes them.

use {
    crate::own_app,
    herdr_mcp::gateway::{Auth, Config, PRESETS, Record, Server, valid_name},
    serde_json::Value,
};

/// What removing a server came to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Removed {
    Done,
    /// It has a sign-in: only Sheprd may drop its credentials.
    SignedIn,
}

/// `add`: a preset's id, `{ service, client_id }` for one that needs an app of
/// the user's own, or `{ name?, url }` / `{ name?, command, args? }`. Answers
/// with the name it got.
pub(crate) fn add(config: &Config, add: &Value) -> Result<String, String> {
    let server = match add {
        Value::String(id) => match own_app::find(id) {
            Some(service) => return Err(service.needs_client()),
            None => PRESETS
                .iter()
                .find(|preset| preset.id == id)
                .ok_or(format!("no preset `{id}`"))?
                .to_server(),
        },
        Value::Object(fields) if fields.contains_key("service") => {
            let text = |key: &str| fields.get(key).and_then(Value::as_str).unwrap_or_default();
            own_app::find(text("service"))
                .ok_or("no such service")?
                .to_server(text("client_id"))?
        },
        Value::Object(fields) => by_hand(fields)?,
        _ => return Err("`add` takes a preset's id or { url } or { command, args }".to_owned()),
    };
    put_new(config, server)
}

fn by_hand(fields: &serde_json::Map<String, Value>) -> Result<Server, String> {
    let text = |key: &str| {
        fields
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let mut server = Server {
        enabled: true,
        ..Server::default()
    };
    match (text("url"), text("command")) {
        (Some(url), None) => {
            server.url = Some(url.to_owned());
            server.auth = match text("auth") {
                // Most remote servers sign in with OAuth, and Sheprd asks for
                // a token instead where one says so.
                None | Some("oauth") => Auth::Oauth,
                Some("none") => Auth::None,
                Some("bearer") => Auth::Bearer,
                Some("header") => Auth::Header,
                Some(other) => return Err(format!("no way to sign in `{other}`")),
            };
            match server.auth {
                Auth::Header => {
                    let header = text("header").ok_or("name the header the key goes in")?;
                    server.header = Some(header.to_owned());
                },
                Auth::Oauth => {
                    server.client_id = text("client_id").map(str::to_owned);
                    if let (None, Some(service)) = (&server.client_id, own_app::of(&server)) {
                        return Err(service.needs_client());
                    }
                },
                _ => {},
            }
        },
        (None, Some(command)) => {
            server.command = Some(command.to_owned());
            server.args = match fields.get("args") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(args)) => args
                    .iter()
                    .map(|arg| arg.as_str().map(str::to_owned))
                    .collect::<Option<_>>()
                    .ok_or("`args` holds only words")?,
                Some(_) => return Err("`args` is a list of words".to_owned()),
            };
        },
        _ => return Err("a server has a `url` or a `command`, not both".to_owned()),
    }
    server.name = match text("name") {
        Some(name) => name.to_owned(),
        None => suggested_name(&server),
    };
    Ok(server)
}

/// A name from where the server is: `linear` for `https://mcp.linear.app/mcp`,
/// `server-github` for `npx -y @modelcontextprotocol/server-github`.
pub(crate) fn suggested_name(server: &Server) -> String {
    let from = match (&server.url, &server.command) {
        (Some(url), _) => {
            let host = url.split("://").nth(1).unwrap_or(url);
            let host = host.split(['/', ':', '?']).next().unwrap_or(host);
            let labels: Vec<&str> = host.split('.').collect();
            // The label before the top-level domain, past `mcp.` and `api.`.
            labels
                .len()
                .checked_sub(2)
                .and_then(|at| labels.get(at))
                .copied()
                .unwrap_or(host)
                .to_owned()
        },
        (None, Some(command)) => {
            let package = server
                .args
                .iter()
                .rev()
                .find(|arg| !arg.starts_with('-'))
                .filter(|_| command.ends_with("npx") || command.ends_with("uvx"));
            let word = package.map_or(command.as_str(), String::as_str);
            let word = word.rsplit('/').next().unwrap_or(word);
            // `@scope/name@1.2` → `name`.
            word.split('@')
                .find(|part| !part.is_empty())
                .unwrap_or(word)
                .to_owned()
        },
        (None, None) => String::new(),
    };
    let name: String = from
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let name = name.trim_matches('-');
    if name.is_empty() {
        "server".to_owned()
    } else {
        name.to_owned()
    }
}

/// Adds `server`, its name made unique (`linear-2`) when one has it, and
/// answers with that name.
pub(crate) fn put_new(config: &Config, mut server: Server) -> Result<String, String> {
    server.enabled = true;
    config
        .edit(|settings| {
            let base = server.name.clone();
            let mut n = 1;
            while settings.active().any(|r| r.server.name == server.name) {
                n += 1;
                server.name = format!("{base}-{n}");
            }
            if !valid_name(&server.name) {
                return Err(herdr_mcp::gateway::Error::Invalid);
            }
            let name = server.name.clone();
            settings.put(None, Record::new(server))?;
            Ok(name)
        })
        .map_err(|error| error.to_string())
}

pub(crate) fn enable(config: &Config, name: &str, on: bool) -> Result<(), String> {
    config
        .edit(|settings| {
            let old = settings.find(name)?.clone();
            if !settings.trusted(&old) {
                // Sheprd's own review approves what it has not seen.
                return Err(herdr_mcp::gateway::Error::Changed);
            }
            let mut next = old.clone();
            next.server.enabled = on;
            settings.put(Some(&old), next)
        })
        .map_err(|error| error.to_string())
}

/// Removes `name` when it keeps no credential; one that does is left for
/// Sheprd, as removing it drops them.
pub(crate) fn remove(config: &Config, name: &str) -> Result<Removed, String> {
    config
        .edit(|settings| {
            let old = settings.find(name)?.clone();
            if old.server.requires_secret() || old.shared {
                return Ok(Removed::SignedIn);
            }
            let mut next = old.clone();
            next.deleted = true;
            settings.put(Some(&old), next)?;
            Ok(Removed::Done)
        })
        .map_err(|error| error.to_string())
}
