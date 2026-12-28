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
//! - `presets`: `{ id, name, kind, target, added, needs?, icon?, about?,
//!   own_app? }`, `needs` naming a program missing here (`npx`), and
//!   `own_app = { console, kind, callback }` saying where the user makes the
//!   app whose client ID it takes, of which kind, and the address to register.
//! - `imports`, once a view looked: `{ id, name, kind, target, source }`
//!   found in Claude's or Codex's settings and not added yet; both may have
//!   one of the same name. The `id` is another once anything of
//!   the server is, and at each launch.
//! - `chats`: the names of the servers a chat does not get, by its window
//!   (`{ ["window-3"] = { "linear" } }`). One not in it gets what a
//!   new one does: those whose `new_chats` is not false.

use {
    crate::{chats, own_app, sheprd::Status},
    herdr_mcp::gateway::{Auth, Config, PRESETS, PresetKind, Record, Server},
    serde_json::{Value, json},
    std::{
        hash::{BuildHasher as _, RandomState},
        path::Path,
        sync::LazyLock,
    },
};

pub(crate) fn view(
    config: Option<&Config>,
    sheprd: bool,
    status: Option<&Status>,
    imports: Option<&[(&'static str, Server)]>,
    mods: Option<&Path>,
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
            if (settings.policies.get(&record.id)).is_some_and(|policy| !policy.future) {
                row["new_chats"] = false.into();
            }
            if let Some(tools) = known.and_then(|known| known.tools) {
                row["tools"] = tools.into();
            }
            if let Some(preset) = PRESETS.iter().find(|preset| preset.matches_server(server)) {
                row["preset"] = preset.id.into();
            } else if let Some(service) = own_app::of(server) {
                row["preset"] = service.id.into();
            }
            row
        })
        .collect();
    let active = records
        .iter()
        .filter(|record| settings.trusted(record) && record.server.enabled)
        .count();
    let npx = herdr_mcp::gateway::command_available("npx");
    let mut presets: Vec<Value> = PRESETS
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
    presets.extend(own_app::SERVICES.iter().map(|service| {
        let added = records
            .iter()
            .filter_map(|record| own_app::of(&record.server))
            .any(|had| had.id == service.id);
        service.row(added)
    }));
    let mut view = json!({
        "available": true,
        "sheprd": sheprd,
        "active": active,
        "servers": servers,
        "presets": presets,
        "chats": mods.map(|mods| chats::without(&settings, mods)).unwrap_or_default(),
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
                json!({
                    "id": import_id(source, server),
                    "name": server.name,
                    "kind": kind(server),
                    "target": target(server),
                    "source": source,
                })
            })
            .collect();
    }
    view
}

/// What names the import `server` of `source`: short, as a view's keys have
/// to be. It is of all the server is, also what no view is shown, so the
/// user's yes to one is never for what it became since. The key it is made
/// with is new at each launch: every mod reads it, and it tells none of them
/// what an argument or address holds.
pub(crate) fn import_id(source: &str, server: &Server) -> String {
    static KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    let whole = json!([source, server]).to_string();
    format!("{}-{:016x}", source.to_lowercase(), KEY.hash_one(whole))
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

/// Where it is, enough to tell servers apart and nothing that could be a
/// secret: `app.mcp` is read by every mod, the windows agents write too.
/// A URL gives its scheme, host and port (`https://mcp.linear.app`); a
/// command its program's file name and the package it runs, when one of its
/// words has exactly a package's shape (`npx @playwright/mcp@0.0.87`).
pub(crate) fn target(server: &Server) -> String {
    match (&server.url, &server.command) {
        (Some(url), _) => origin(url),
        (None, Some(command)) => {
            let program = command.rsplit(['/', '\\']).next().unwrap_or(command);
            match runs(program, &server.args) {
                Some(package) => format!("{program} {package}"),
                None => program.to_owned(),
            }
        },
        (None, None) => String::new(),
    }
}

/// The package a runner (`npx`, `bunx`, `uvx`, `pnpm dlx`) runs: its first
/// word after the flags known to take no value, when that word has exactly a
/// package's shape. Any other flag first, and nothing is shown.
fn runs<'a>(program: &str, args: &'a [String]) -> Option<&'a str> {
    let program = program.trim_end_matches(".cmd").trim_end_matches(".exe");
    let mut args = args.iter().map(String::as_str);
    match program {
        "npx" | "bunx" | "uvx" => {},
        "pnpm" if args.next() == Some("dlx") => {},
        _ => return None,
    }
    let first = args.find(|arg| !matches!(*arg, "-y" | "--yes" | "-q" | "--quiet"))?;
    package(first).then_some(first)
}

/// `https://user:pw@host:8080/mcp/key?x#y` → `https://host:8080`.
fn origin(url: &str) -> String {
    let (scheme, rest) = url.split_once("://").unwrap_or(("", url));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let scheme_ok = scheme
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    if scheme.is_empty() || !scheme_ok {
        host.to_owned()
    } else {
        format!("{scheme}://{host}")
    }
}

/// `@scope/name`, `@scope/name@1.2.3`, `name@1.2` or `name@latest`.
fn package(arg: &str) -> bool {
    let word = |part: &str| {
        !part.is_empty()
            && part.len() <= 64
            && part
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._-".contains(c))
    };
    let version = |v: &str| {
        v == "latest"
            || (v.starts_with(|c: char| c.is_ascii_digit())
                && v.len() <= 32
                && v.chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)))
    };
    let (name, version_ok) = match arg.strip_prefix('@') {
        Some(scoped) => match scoped.split_once('@') {
            Some((name, v)) => (name, version(v)),
            None => (scoped, true),
        },
        None => match arg.split_once('@') {
            Some((name, v)) => (name, version(v) && word(name)),
            None => return false,
        },
    };
    if !version_ok {
        return false;
    }
    if arg.starts_with('@') {
        matches!(name.split_once('/'), Some((scope, pkg)) if word(scope) && word(pkg))
    } else {
        true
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
