//! `app.mcp`, what views draw:
//!
//! - `available`, `error?`: whether the app's list could be read.
//! - `active`: how many servers a chat gets now.
//! - `servers`: `{ name, kind = "http" | "command", target, enabled, state,
//!   auth, binding?, keys?, problem?, tools?, preset? }`, where `state` is `ready`,
//!   `off`, `unknown` (keyring unavailable), `sign_in` (it needs a sign-in or a key) or `signing_in` (the
//!   user's browser has it). `problem` says why the last sign-in did not work,
//!   and `keys` names what the user has to type, when that is no one token.
//! - `presets`: `{ id, name, kind, target, added, needs?, icon?, about?,
//!   own_app? }`, `needs` naming a program missing here (`npx`), and
//!   `own_app = { console, kind, callback }` saying where the user makes the
//!   app whose client ID it takes, of which kind, and the address to register.
//! - `imports`, once a view looked: `{ id, name, kind, target, source, limited?,
//!   off? }`, `limited` when it is kept to some folders there, found in Claude's, Codex's or Sheprd's settings and not added yet; two
//!   may have one of the same name. The `id` is another once anything of
//!   the server is, and at each launch.
//! - `chats`: the names of the servers a chat does not get, by its window
//!   (`{ ["window-3"] = { "linear" } }`). One not in it gets what a
//!   new one does: those whose `new_chats` is not false.

use {
    crate::{chats, edit, look, own::Found, own_app, sign_in::Stage, state::Known},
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
    known: &Known,
    imports: Option<&[Found]>,
    mods: Option<&Path>,
) -> Value {
    let settings = match config.map(Config::read) {
        Some(Ok(settings)) => settings,
        Some(Err(error)) => return unavailable(&crate::own::told(&error)),
        None => return unavailable("This app has no list of servers"),
    };
    let records: Vec<&Record> = settings.active().collect();
    let servers: Vec<Value> = records
        .iter()
        .map(|record| {
            let server = &record.server;
            let key = record.key().ok();
            let stage = key.as_ref().and_then(|key| known.stages.get(key));
            let state = if !server.enabled {
                "off"
            } else if server.auth == Auth::None
                || key.as_ref().is_some_and(|key| {
                    known
                        .signed_in
                        .as_ref()
                        .is_ok_and(|signed| signed.contains(key))
                })
            {
                "ready"
            } else if matches!(stage, Some(Stage::Waiting(_))) {
                "signing_in"
            } else if known.signed_in.is_err() {
                "unknown"
            } else {
                "sign_in"
            };
            let mut row = json!({
                "name": server.name,
                "kind": kind(server),
                "target": target(server),
                "enabled": server.enabled,
                "state": state,
                "auth": auth(server.auth),
            });
            if (settings.policies.get(&record.id)).is_some_and(|policy| !policy.future) {
                row["new_chats"] = false.into();
            }
            if let Some(Stage::Failed(why)) = stage {
                row["problem"] = why.as_str().into();
            }
            if server.auth == Auth::Header {
                row["keys"] = edit::keys(server).into();
            }
            if state == "unknown" {
                if let Err(error) = &known.signed_in {
                    row["problem"] = error.as_str().into();
                }
            } else if let Some(Stage::Waiting(attempt)) = stage {
                row["binding"] = attempt.as_str().into();
            } else if let Some(key) = &key {
                row["binding"] = opaque(key).into();
            }
            let tools = key.as_ref().and_then(|key| known.tools.get(key));
            if let Some(tools) = tools {
                row["tools"] = (*tools).into();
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
            if let Some(look) = look::look(preset.id) {
                row["icon"] = look.icon.into();
                row["about"] = look.about.into();
            }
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
        "active": active,
        "servers": servers,
        "presets": presets,
        "chats": mods.map(|mods| chats::without(&settings, mods)).unwrap_or_default(),
    });
    if let Some(imports) = imports {
        view["imports"] = imports
            .iter()
            .filter(|Found { server, .. }| {
                !records.iter().any(|record| {
                    record.server.url == server.url
                        && record.server.command == server.command
                        && record.server.args == server.args
                })
            })
            .map(|found| {
                let server = &found.server;
                let mut row = json!({
                    "id": import_id(found),
                    "name": server.name,
                    "kind": kind(server),
                    "target": target(server),
                    "source": found.source,
                });
                if found.limited {
                    row["limited"] = true.into();
                }
                if !server.enabled {
                    row["off"] = true.into();
                }
                row
            })
            .collect();
    }
    view
}

/// What names the import `found`: short, as a view's keys have
/// to be. It is of all the server is, also what no view is shown, so the
/// user's yes to one is never for what it became since. The key it is made
/// with is new at each launch: every mod reads it, and it tells none of them
/// what an argument or address holds.
pub(crate) fn import_id(found: &Found) -> String {
    let Found {
        source,
        server,
        limited,
    } = found;
    let whole = json!([source, server, limited]).to_string();
    format!("{}-{}", source.to_lowercase(), opaque(&whole))
}

/// Per-launch handles keep both the record id and its credential binding
/// private from mods. Replacing a record or changing its destination retires it.
pub(crate) fn opaque(key: &str) -> String {
    static KEY: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    format!("{:016x}", KEY.hash_one(key))
}

fn unavailable(error: &str) -> Value {
    json!({ "available": false, "error": error, "active": 0, "servers": [], "presets": [] })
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
        (Some(url), _) => moonframe_providers::mcp::server_origin(url).unwrap_or_default(),
        (None, Some(command)) => {
            let (command, args) = match server.args.as_slice() {
                [mcp, apps, child, rest @ ..]
                    if mcp == "mcp"
                        && apps == "apps"
                        && std::env::current_exe().is_ok_and(|exe| exe == Path::new(command)) =>
                {
                    (child, rest)
                },
                args => (command, args),
            };
            let program = command.rsplit(['/', '\\']).next().unwrap_or(command);
            match runs(program, args) {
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
        Auth::ClientCredentials => "client_credentials",
    }
}
