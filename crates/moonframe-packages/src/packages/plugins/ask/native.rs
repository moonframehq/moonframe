//! Plain-English descriptions for built-in (`kind = "native"`) providers
//! declared by a plugin, including what their `[settings]` enable: never a raw
//! JSON dump, and never trusting plugin-authored labels like `title`.

mod speech;
#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;

use {
    super::{Ask, printable},
    serde_json::{Map, Value},
    std::collections::BTreeSet,
};

struct Native {
    name: &'static str,
    title: &'static str,
    icon: &'static str,
    what: &'static str,
}

/// Built-in native providers the app knows, in the host's own words.
const KNOWN: &[Native] = &[
    // keep-sorted start
    Native {
        name: "about",
        title: "Read app version",
        icon: "info",
        what: "Reads the app's version.",
    },
    Native {
        name: "accounts",
        title: "Use your connected accounts",
        icon: "key-round",
        what: "Uses the accounts you signed in to.",
    },
    Native {
        name: "acp",
        title: "Start coding agents",
        icon: "terminal",
        what: "Starts coding agents that run on this computer with your access.",
    },
    Native {
        name: "agent_skill",
        title: "Manage agent skills",
        icon: "sparkles",
        what: "Reads and writes the app's agent skill files.",
    },
    Native {
        name: "audio",
        title: "Record and read audio",
        icon: "mic",
        what: "Records from your microphone and reads audio files.",
    },
    Native {
        name: "boards",
        title: "Read and change boards",
        icon: "layout-grid",
        what: "Reads and changes your boards.",
    },
    Native {
        name: "calendars",
        title: "Read your calendars",
        icon: "calendar-days",
        what: "Reads events from your calendars.",
    },
    Native {
        name: "chat",
        title: "Manage your chats",
        icon: "message-square",
        what: "Starts and manages chats and coding agents with your access.",
    },
    Native {
        name: "clock",
        title: "Read the time",
        icon: "clock",
        what: "Reads the current time.",
    },
    Native {
        name: "connections",
        title: "Manage your connections",
        icon: "link",
        what: "Reads and changes your connected services.",
    },
    Native {
        name: "demos",
        title: "Open demo apps",
        icon: "layout-grid",
        what: "Opens demo apps on this computer.",
    },
    Native {
        name: "diagrams",
        title: "Read and save diagrams",
        icon: "layers",
        what: "Reads and saves diagram files.",
    },
    Native {
        name: "diskmap",
        title: "Scan disk usage",
        icon: "hard-drive",
        what: "Scans folders on this computer to measure disk usage.",
    },
    Native {
        name: "docs",
        title: "Read and save files",
        icon: "file-text",
        what: "Reads and saves files in your workspace.",
    },
    Native {
        name: "edit",
        title: "Edit media tracks",
        icon: "film",
        what: "Reads and edits media project files.",
    },
    Native {
        name: "env",
        title: "Use secrets and signing",
        icon: "lock",
        what: "Reads your environment secrets and signs commits.",
    },
    Native {
        name: "events",
        title: "Read what your services report",
        icon: "activity",
        what: "Reads the builds, alerts and messages of the services you connected.",
    },
    Native {
        name: "feeds",
        title: "Follow web feeds",
        icon: "rss",
        what: "Fetches RSS and Atom feeds from the web.",
    },
    Native {
        name: "files",
        title: "Read your files",
        icon: "folder",
        what: "Reads files in your workspace.",
    },
    Native {
        name: "folders",
        title: "Browse your folders",
        icon: "folder",
        what: "Reads folders and files on this computer.",
    },
    Native {
        name: "fs",
        title: "Access your files",
        icon: "folder",
        what: "Reads and changes files on this computer.",
    },
    Native {
        name: "git",
        title: "Use Git",
        icon: "git-branch",
        what: "Reads your Git repositories and can commit or push with your access.",
    },
    Native {
        name: "github",
        title: "Use GitHub",
        icon: "git-branch",
        what: "Connects to GitHub with your account.",
    },
    Native {
        name: "gitlab",
        title: "Use GitLab",
        icon: "gitlab",
        what: "Connects to GitLab with your account.",
    },
    Native {
        name: "history",
        title: "Read chat transcripts",
        icon: "history",
        what: "Reads your saved chat transcripts.",
    },
    Native {
        name: "launcher_apps",
        title: "Find and open apps",
        icon: "search",
        what: "Lists installed apps and can open them.",
    },
    Native {
        name: "library",
        title: "Read your documents",
        icon: "book-open",
        what: "Reads and indexes your documents.",
    },
    Native {
        name: "location",
        title: "Use your location",
        icon: "map-pin",
        what: "Reads your computer's location.",
    },
    Native {
        name: "mcp",
        title: "Manage MCP servers",
        icon: "link",
        what: "Reads and changes your MCP tool servers.",
    },
    Native {
        name: "media",
        title: "Access your media",
        icon: "film",
        what: "Reads and saves media files.",
    },
    Native {
        name: "memories",
        title: "Read and save memories",
        icon: "brain",
        what: "Reads and changes what you and your agents remember across Moonframe apps.",
    },
    Native {
        name: "msgvault",
        title: "Read your email archive",
        icon: "mail",
        what: "Reads your local email archive.",
    },
    Native {
        name: "notes",
        title: "Read and edit your notes",
        icon: "book-open",
        what: "Reads and edits the markdown files in your Commonplace vault.",
    },
    Native {
        name: "past",
        title: "Search past chats",
        icon: "history",
        what: "Searches your past agent chats on this computer.",
    },
    Native {
        name: "pi",
        title: "Run Pi coding agent",
        icon: "terminal",
        what: "Runs the Pi coding agent with your access.",
    },
    Native {
        name: "planner",
        title: "Read and edit plans",
        icon: "calendar-days",
        what: "Reads and edits your planner data.",
    },
    Native {
        name: "procs",
        title: "Inspect running programs",
        icon: "activity",
        what: "Lists and manages running programs on this computer.",
    },
    Native {
        name: "projects",
        title: "Manage your projects",
        icon: "folder-git-2",
        what: "Reads and changes your projects.",
    },
    Native {
        name: "repo",
        title: "Read repository",
        icon: "git-branch",
        what: "Reads and changes files in your repository.",
    },
    Native {
        name: "runs",
        title: "Read agent activity",
        icon: "activity",
        what: "Reads your agents' runs and activity.",
    },
    Native {
        name: "shared",
        title: "Sync shared data",
        icon: "cloud",
        what: "Syncs shared app data.",
    },
    Native {
        name: "shell",
        title: "Run commands in your shell",
        icon: "terminal",
        what: "Runs commands in your login shell with your access.",
    },
    Native {
        name: "speech",
        title: "Use your microphone",
        icon: "mic",
        what: "Records from your microphone and turns speech into text.",
    },
    Native {
        name: "terminals",
        title: "Open terminals",
        icon: "terminal",
        what: "Runs terminal sessions with your access.",
    },
    Native {
        name: "torrent",
        title: "Download torrents",
        icon: "download",
        what: "Connects to peers and downloads files.",
    },
    Native {
        name: "usage",
        title: "Read usage and sign-ins",
        icon: "key-round",
        what: "Reads your AI usage, browser cookies, Keychain items, and SSH hosts.",
    },
    Native {
        name: "voice",
        title: "Use your microphone",
        icon: "mic",
        what: "Listens to your microphone and reads answers aloud, on this computer by default.",
    },
    Native {
        name: "words",
        title: "Transcribe audio files",
        icon: "audio-lines",
        what: "Transcribes media files into timed words.",
    },
    // keep-sorted end
];

/// Access roles that can be combined when they grant the exact same mods.
const ACCESS_ROLES: &[(&str, &str)] = &[
    ("readers", "read"),
    ("editors", "edit"),
    ("writers", "write"),
    ("accounts", "account"),
    ("adders", "add"),
    ("apps", "app"),
    ("env", "environment"),
    ("files", "file"),
    ("folders", "folder"),
];

/// Other gate keys naming mods by what they do. Every phrase is unique so
/// distinct gate keys can never render identically and bypass update approval.
const ACTION_ROLES: &[(&str, &str)] = &[
    ("talkers", "voice started by"),
    ("starters", "started by"),
    ("runners", "commands run by"),
    ("recorders", "recorded by"),
    ("managers", "managed by"),
    ("keepers", "kept by"),
    ("launchers", "apps launched by"),
    ("openers", "opened by"),
    ("owners", "owned by"),
    ("askers", "asked by"),
    ("components", "allowed components:"),
    ("within", "scoped to"),
];

/// What a native provider asks to do, in one or more plain-English [`Ask`] rows.
pub(super) fn asks(from: Option<&str>, name: &str, settings: &Value) -> Vec<Ask> {
    let (title, icon, mut base) = match KNOWN.iter().find(|one| one.name == name) {
        Some(known) => (known.title, known.icon, known.what.to_owned()),
        None => (
            "Use a built-in feature",
            "layers",
            format!("Uses the app's built-in {} feature.", printable(name)),
        ),
    };
    let mut rows = Vec::new();
    let mut notes = Vec::new();
    let mut extra_rows = Vec::new();

    if let Some(table) = settings.as_object() {
        let mut handled = BTreeSet::new();
        if matches!(name, "voice" | "speech" | "words") {
            let external_default =
                speech::collect(name, table, &mut handled, &mut notes, &mut extra_rows);
            if name == "voice" && external_default {
                base = "Listens to your microphone and reads answers aloud.".to_owned();
            }
        }
        gate_notes(table, &mut handled, &mut notes);
        other_notes(table, &handled, &mut notes);
    } else if !settings.is_null() {
        notes.push(format!("settings: {}", printable(&settings.to_string())));
    }

    let mut what = base;
    if !notes.is_empty() {
        what.push(' ');
        what.push_str(&sentence(&notes.join("; ")));
    }
    rows.push(Ask::new((title, icon), prefixed(from, what)));
    for mut extra in extra_rows {
        extra.what = prefixed(from, extra.what);
        rows.push(extra);
    }
    rows
}

fn prefixed(from: Option<&str>, what: String) -> String {
    match from {
        Some(from) => format!("{}: {what}", printable(from)),
        None => what,
    }
}

/// Capitalizes the first ASCII letter and ends with a period.
fn sentence(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 1);
    let mut chars = text.chars();
    if let Some(first) = chars.next() {
        out.extend(first.to_uppercase());
        out.push_str(chars.as_str());
    }
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}

/// Summarizes gate keys (mods trusted by the provider) in plain English,
/// combining access roles that name the exact same mods.
fn gate_notes(table: &Map<String, Value>, handled: &mut BTreeSet<String>, notes: &mut Vec<String>) {
    // Group access roles (read, edit, write, ...) that share identical non-empty mod lists.
    let mut grouped: Vec<(Vec<&'static str>, Vec<String>)> = Vec::new();
    for &(key, role) in ACCESS_ROLES {
        let Some(value) = table.get(key) else {
            continue;
        };
        let Some(mods) = string_list(value) else {
            continue;
        };
        handled.insert(key.to_owned());
        if mods.is_empty() {
            continue;
        }
        if let Some((roles, _)) = grouped.iter_mut().find(|(_, existing)| *existing == mods) {
            roles.push(role);
        } else {
            grouped.push((vec![role], mods));
        }
    }
    for (roles, mods) in grouped {
        notes.push(format!(
            "{} access for {}",
            join_and(&roles),
            join_and(&mods)
        ));
    }

    for &(key, phrase) in ACTION_ROLES {
        let Some(value) = table.get(key) else {
            continue;
        };
        let Some(mods) = string_list(value) else {
            continue;
        };
        handled.insert(key.to_owned());
        if mods.is_empty() {
            continue;
        }
        notes.push(format!("{phrase} {}", join_and(&mods)));
    }

    if let Some(allow) = table.get("allow").and_then(Value::as_object) {
        handled.insert("allow".to_owned());
        if !allow.is_empty() {
            let entries: Vec<String> = allow
                .iter()
                .map(|(mod_name, level)| {
                    let level = level
                        .as_str()
                        .map(token)
                        .unwrap_or_else(|| printable(&level.to_string()));
                    format!("{} ({level})", token(mod_name))
                })
                .collect();
            notes.push(format!("unasked tool access: {}", entries.join(", ")));
        }
    }
}

/// Formats any remaining setting keys not covered above so no setting change
/// is ever silently dropped or hidden.
fn other_notes(table: &Map<String, Value>, handled: &BTreeSet<String>, notes: &mut Vec<String>) {
    let mut extras = Vec::new();
    for (key, value) in table {
        if handled.contains(key) {
            continue;
        }
        let shown = match value {
            Value::String(s) if s.is_empty() => continue,
            Value::Array(list) if list.is_empty() => continue,
            Value::String(s) => token(s),
            Value::Bool(b) => b.to_string(),
            Value::Number(n) => n.to_string(),
            Value::Array(_) => match string_list(value) {
                Some(items) => format!("[{}]", items.join(", ")),
                None => printable(&value.to_string()),
            },
            _ => printable(&value.to_string()),
        };
        extras.push(format!("{} = {shown}", token(key)));
    }
    if !extras.is_empty() {
        notes.push(format!("sets {}", extras.join(", ")));
    }
}

/// Formats an untrusted identifier or value unambiguously: plain tokens with
/// only identifier characters stay unquoted; anything containing spaces,
/// punctuation, quotes, or escaped characters is double-quoted so list
/// boundaries cannot be spoofed across updates.
fn token(text: &str) -> String {
    let safe = printable(text);
    let plain = !safe.is_empty()
        && safe == text
        && safe
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '#' | '/' | '*'));
    if plain {
        safe
    } else {
        format!("{safe:?}")
    }
}

fn string_list(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(token))
        .collect()
}

fn join_and<S: AsRef<str>>(items: &[S]) -> String {
    join_list(items, "and")
}

fn join_or<S: AsRef<str>>(items: &[S]) -> String {
    join_list(items, "or")
}

fn join_list<S: AsRef<str>>(items: &[S], conjunction: &str) -> String {
    match items {
        [] => String::new(),
        [one] => one.as_ref().to_owned(),
        [first, second] => format!("{} {conjunction} {}", first.as_ref(), second.as_ref()),
        many => {
            let (last, rest) = many.split_last().unwrap_or((&many[0], &[]));
            let head: Vec<&str> = rest.iter().map(AsRef::as_ref).collect();
            format!("{}, {conjunction} {}", head.join(", "), last.as_ref())
        },
    }
}
