//! Changes to the app's list, each under its lock, and the keys the user
//! gives for a server.

use {
    crate::{
        own::{Found, told},
        own_app,
    },
    herdr_mcp::gateway::{Auth, Config, Keys, PRESETS, Record, Server, SignedIn, valid_name},
    secrecy::SecretString,
    serde_json::Value,
    std::thread,
};

pub(crate) struct Created {
    pub(crate) name: String,
    pub(crate) binding: String,
}

/// `add`: a preset's id, `{ service, client_id, read_only? }` for one that
/// needs an app of the user's own, or `{ name?, url }` / `{ name?, command, args? }`. Answers
/// with the name it got.
pub(crate) fn add(config: &Config, add: &Value) -> Result<Created, String> {
    let mut server = match add {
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
            let read_only = fields.get("read_only") == Some(&Value::Bool(true));
            own_app::find(text("service"))
                .ok_or("no such service")?
                .to_server(text("client_id"), read_only)?
        },
        Value::Object(fields) => by_hand(fields)?,
        _ => return Err("`add` takes a preset's id or { url } or { command, args }".to_owned()),
    };
    server.enabled = true;
    put_new(config, server, false)
}

/// Adds one another app has, on or off as it is there. One that app keeps to
/// some folders goes to no chat here until the user gives it to one.
pub(crate) fn import(config: &Config, found: &Found) -> Result<Created, String> {
    put_new(config, found.server.clone(), found.limited)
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
                // Most remote servers sign in with OAuth.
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
    if fields.get("apps") == Some(&Value::Bool(true)) {
        let command = server.command.take().ok_or("MCP Apps needs a command")?;
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        server.command = Some(
            exe.into_os_string()
                .into_string()
                .map_err(|_| "Invalid app path")?,
        );
        server
            .args
            .splice(..0, ["mcp".to_owned(), "apps".to_owned(), command]);
    }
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
/// answers with that name. A `limited` one is off in every chat at first.
fn put_new(config: &Config, mut server: Server, limited: bool) -> Result<Created, String> {
    if let Some(service) = own_app::lacks_client(&server) {
        return Err(service.needs_client());
    }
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
            let record = Record::new(server);
            let binding = crate::view::opaque(&record.key()?);
            let id = record.id;
            settings.put(None, record)?;
            if limited {
                settings.policies.entry(id).or_default().future = false;
            }
            Ok(Created { name, binding })
        })
        .map_err(|error| told(&error))
}

pub(crate) fn enable(config: &Config, name: &str, on: bool) -> Result<(), String> {
    config
        .edit(|settings| {
            let old = settings.find(name)?.clone();
            let mut next = old.clone();
            next.server.enabled = on;
            settings.put(Some(&old), next)
        })
        .map_err(|error| told(&error))
}

/// Removes `name`, with its sign-in.
pub(crate) fn remove(config: &Config, name: &str) -> Result<(), String> {
    let record = find(config, name)?;
    // First, as a sign-in is found by the server it is for. A keyring that
    // can't be used must not keep a server the user wants gone.
    let signed_in = (record.server.auth == Auth::Oauth)
        .then(|| config.sign_out(&record))
        .transpose()
        .unwrap_or_else(|error| {
            tracing::warn!("mcp: the sign-in of {name} is not revoked: {error}");
            None
        })
        .flatten();
    config
        .edit(|settings| {
            let old = settings.find(name)?.clone();
            let mut next = old.clone();
            if old.key()? != record.key()? {
                return Err(herdr_mcp::gateway::Error::Changed);
            }
            next.deleted = true;
            settings.put(Some(&old), next)
        })
        .map_err(|error| told(&error))?;
    crate::permissions::Rules::removed(config, &record);
    revoke(name, signed_in);
    Ok(())
}

/// Has the service end a sign-in, so that no copy of its tokens works. It is
/// already gone from here, so the user waits for no network and is told
/// nothing if the service has no way to do it.
fn revoke(name: &str, signed_in: Option<SignedIn>) {
    let Some(signed_in) = signed_in else {
        return;
    };
    let name = name.to_owned();
    let spawned = thread::Builder::new()
        .name("mcp-sign-out".to_owned())
        .spawn(move || match signed_in.revoke() {
            Ok(true) => tracing::debug!("mcp: {name} ended its sign-in"),
            Ok(false) => tracing::info!("mcp: {name} has no way to be told to end a sign-in"),
            Err(error) => tracing::warn!("mcp: {name} did not end its sign-in: {error}"),
        });
    if let Err(error) = spawned {
        tracing::warn!("mcp: can't tell a server to end a sign-in: {error}");
    }
}

pub(crate) fn find(config: &Config, name: &str) -> Result<Record, String> {
    let settings = config.read().map_err(|error| told(&error))?;
    settings
        .find(name)
        .cloned()
        .map_err(|_| format!("no server `{name}`"))
}

/// The names of the keys a server takes besides a bearer token: headers, then
/// parts of its address.
pub(crate) fn keys(server: &Server) -> Vec<&str> {
    (server.secret_headers())
        .chain(server.params.iter().map(String::as_str))
        .collect()
}

/// Keeps what the user typed for `record`: a token, or a value for each of
/// [`keys`] by its name.
pub(crate) fn keep(config: &Config, record: &Record, typed: &Value) -> Result<(), String> {
    let name = &record.server.name;
    let server = &record.server;
    let secret = |value: &Value| {
        let text = value.as_str().map(str::trim).unwrap_or_default();
        (!text.is_empty())
            .then(|| SecretString::from(text.to_owned()))
            .ok_or("Type the key first.".to_owned())
    };
    let saved = match server.auth {
        Auth::Bearer => config.save_secret(record, secret(typed)?),
        Auth::Header => {
            // A server with one key may be given it as a token.
            let only = keys(server).len() == 1;
            let value = |name: &str| match typed {
                Value::String(_) if only => secret(typed),
                typed => secret(&typed[name]),
            };
            let read = |names: &mut dyn Iterator<Item = &str>| {
                names
                    .map(|name| Ok((name.to_owned(), value(name)?)))
                    .collect::<Result<_, String>>()
            };
            config.save_keys(record, Keys {
                headers: read(&mut server.secret_headers())?,
                params: read(&mut server.params.iter().map(String::as_str))?,
            })
        },
        _ => return Err(format!("`{name}` takes no key")),
    };
    saved.map_err(|error| told(&error))
}

/// Drops the sign-in or key of `name`.
pub(crate) fn sign_out(config: &Config, name: &str) -> Result<(), String> {
    let signed_in = config
        .sign_out(&find(config, name)?)
        .map_err(|error| told(&error))?;
    revoke(name, signed_in);
    Ok(())
}
