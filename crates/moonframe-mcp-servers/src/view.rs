//! `app.mcp`, what views draw:
//!
//! - `available`, `error?`: whether Sheprd's settings could be read.
//! - `sheprd`: whether Sheprd is installed here, to sign in and say each
//!   server's state.
//! - `active`: how many servers a chat gets now.
//! - `servers`: `{ name, kind = "http" | "command", target, enabled, state,
//!   auth, shared, tools?, preset? }`, where `state` is `ready`, `off`,
//!   `sign_in` (Sheprd needs a sign-in or token), `approval` (Sheprd has not
//!   approved it yet) or `unknown` (it needs a sign-in, and Sheprd is not
//!   here to say whether it has one).
//! - `presets`: `{ id, name, kind, target, added, needs? }`, `needs` naming
//!   a program missing here (`npx`).
//! - `imports`, once a view looked: `{ name, kind, target, source }` found
//!   in Claude's or Codex's settings and not added yet.

use {
    crate::sheprd::Status,
    herdr_mcp::gateway::{Auth, Config, PRESETS, PresetKind, Record, Server},
    serde_json::{Value, json},
};

pub(crate) fn view(
    config: Option<&Config>,
    sheprd: bool,
    status: Option<&Status>,
    imports: Option<&[(&'static str, Server)]>,
) -> Value {
    let settings = match config.map(Config::read) {
        Some(Ok(settings)) => settings,
        Some(Err(error)) => return unavailable(sheprd, &error.to_string()),
        None => return unavailable(sheprd, "Sheprd's settings folder is unknown here"),
    };
    let records: Vec<&Record> = settings.active().collect();
    let servers: Vec<Value> = records
        .iter()
        .map(|record| {
            let server = &record.server;
            let known = status.and_then(|status| status.get(&server.name));
            let state = if !settings.trusted(record) {
                "approval"
            } else if !server.enabled {
                "off"
            } else if !server.requires_secret() {
                "ready"
            } else {
                match known.map(|known| known.status.as_str()) {
                    Some("enabled") => "ready",
                    Some("approval required") => "approval",
                    Some(_) => "sign_in",
                    None => "unknown",
                }
            };
            let mut row = json!({
                "name": server.name,
                "kind": kind(server),
                "target": target(server),
                "enabled": server.enabled,
                "state": state,
                "auth": auth(server.auth),
                "shared": record.shared,
            });
            if let Some(tools) = known.and_then(|known| known.tools) {
                row["tools"] = tools.into();
            }
            if let Some(preset) = PRESETS.iter().find(|preset| preset.matches_server(server)) {
                row["preset"] = preset.id.into();
            }
            row
        })
        .collect();
    let active = records
        .iter()
        .filter(|record| settings.trusted(record) && record.server.enabled)
        .count();
    let npx = herdr_mcp::gateway::command_available("npx");
    let presets: Vec<Value> = PRESETS
        .iter()
        .map(|preset| {
            let mut row = json!({
                "id": preset.id,
                "name": preset.name,
                "kind": match preset.kind { PresetKind::Http { .. } => "http", PresetKind::Command { .. } => "command" },
                "target": preset.target_display(),
                "added": records.iter().any(|record| preset.matches_server(&record.server)),
            });
            if preset.uses_npx() && !npx {
                row["needs"] = "npx".into();
            }
            row
        })
        .collect();
    let mut view = json!({
        "available": true,
        "sheprd": sheprd,
        "active": active,
        "servers": servers,
        "presets": presets,
    });
    if let Some(imports) = imports {
        view["imports"] = imports
            .iter()
            .filter(|(_, server)| {
                !records.iter().any(|record| {
                    record.server.url == server.url
                        && record.server.command == server.command
                        && record.server.args == server.args
                })
            })
            .map(|(source, server)| {
                json!({ "name": server.name, "kind": kind(server), "target": target(server), "source": source })
            })
            .collect();
    }
    view
}

fn unavailable(sheprd: bool, error: &str) -> Value {
    json!({ "available": false, "error": error, "sheprd": sheprd, "active": 0, "servers": [], "presets": [] })
}

fn kind(server: &Server) -> &'static str {
    if server.url.is_some() {
        "http"
    } else {
        "command"
    }
}

/// Where it is, as the user would type it, less what could be a secret:
/// `app.mcp` is read by every mod, the windows agents write too. A URL
/// keeps its scheme, host, port and path. A command's words show only when
/// they are plainly harmless (flags, paths, package names, plain words);
/// any other value is masked, as is whatever follows `=`.
pub(crate) fn target(server: &Server) -> String {
    match (&server.url, &server.command) {
        (Some(url), _) => bare_url(url),
        (None, Some(command)) => {
            let mut words = vec![command.clone()];
            let mut after_secret = false;
            for arg in &server.args {
                words.push(if after_secret {
                    MASK.to_owned()
                } else {
                    safe_arg(arg)
                });
                after_secret = arg.starts_with('-') && !arg.contains('=') && secret_flag(arg);
            }
            words.join(" ")
        },
        (None, None) => String::new(),
    }
}

const MASK: &str = "•••";

fn safe_arg(arg: &str) -> String {
    if arg.contains("://") {
        return bare_url(arg);
    }
    // `--token=x`, `-e KEY=x`'s `KEY=x`.
    if let Some((name, _)) = arg.split_once('=') {
        return format!("{name}={MASK}");
    }
    if let Some(flag) = arg.strip_prefix('-') {
        // `-psecret`: a short flag with its value attached.
        let attached = !flag.starts_with('-') && flag.chars().count() > 1;
        return if attached || !plain(flag.trim_start_matches('-')) {
            MASK.to_owned()
        } else {
            arg.to_owned()
        };
    }
    let path = arg.starts_with('/') || arg.starts_with("~/") || arg.starts_with("./");
    // `@scope/name@1.2`, `name@1.2`: a package and its version.
    let package = arg.contains('@')
        && arg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@/._-".contains(c));
    if path || package || plain(arg) {
        arg.to_owned()
    } else {
        MASK.to_owned()
    }
}

/// `--api-key`, `--token`: a flag whose value is a secret, whatever it looks like.
fn secret_flag(flag: &str) -> bool {
    let flag = flag.to_ascii_lowercase();
    [
        "key",
        "token",
        "secret",
        "password",
        "auth",
        "credential",
        "header",
    ]
    .iter()
    .any(|word| flag.contains(word))
}

/// A short word of letters and hyphens: `stdio`, `serve`, `headless`.
fn plain(word: &str) -> bool {
    !word.is_empty()
        && word.len() <= 32
        && word.chars().all(|c| c.is_ascii_alphabetic() || c == '-')
}

/// `https://user:pw@host:8080/mcp?key=x#y` → `https://host:8080/mcp`.
fn bare_url(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let (authority, path) = rest.find('/').map_or((rest, ""), |at| rest.split_at(at));
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    if scheme.is_empty() {
        format!("{host}{path}")
    } else {
        format!("{scheme}://{host}{path}")
    }
}

fn auth(auth: Auth) -> &'static str {
    match auth {
        Auth::None => "none",
        Auth::Oauth => "oauth",
        Auth::Bearer => "bearer",
        Auth::Header => "header",
    }
}
