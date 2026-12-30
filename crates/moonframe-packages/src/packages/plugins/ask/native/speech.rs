//! Speech and voice native provider settings (`voice`, `speech`, `words`):
//! summarizes remote speech services and local commands into dedicated
//! plain-English [`Ask`] rows without trusting plugin-authored labels.

use {
    super::{Ask, join_or, printable, token},
    serde_json::{Map, Value},
    std::collections::{BTreeMap, BTreeSet},
};

/// Remote speech providers known to `moonframe-speech`, with their canonical
/// display name and standard API key environment variable.
const SPEECH_SERVICES: &[(&str, &str, &str)] = &[
    // keep-sorted start
    ("deepgram", "Deepgram", "DEEPGRAM_API_KEY"),
    ("elevenlabs", "ElevenLabs", "ELEVENLABS_API_KEY"),
    ("gemini", "Gemini", "GEMINI_API_KEY"),
    ("google", "Google", "GOOGLE_API_KEY"),
    ("groq", "Groq", "GROQ_API_KEY"),
    ("mistral", "Mistral", "MISTRAL_API_KEY"),
    ("openai", "OpenAI", "OPENAI_API_KEY"),
    ("openrouter", "OpenRouter", "OPENROUTER_API_KEY"),
    // keep-sorted end
];

/// Summarizes `[settings.engines]` and `[settings.voices]` into dedicated rows
/// for online services and local commands, preserving unrecognized entries and
/// reflecting `prefer` defaults so remote or command defaults are never hidden.
/// Returns whether a service or program can run by default.
pub(super) fn collect(
    provider_name: &str,
    table: &Map<String, Value>,
    handled: &mut BTreeSet<String>,
    notes: &mut Vec<String>,
    extra_rows: &mut Vec<Ask>,
) -> bool {
    // As the app reads it, which skips what is no name: a list with something
    // else in it is shown as it is as well.
    let ordered: Vec<&str> = table
        .get("prefer")
        .and_then(Value::as_array)
        .map(|list| list.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let preferred: BTreeSet<&str> = ordered.iter().copied().collect();
    if matches!(provider_name, "speech" | "voice" | "words") {
        if let Some(list) = table.get("prefer").and_then(Value::as_array)
            && list.iter().all(Value::is_string)
        {
            handled.insert("prefer".to_owned());
            // What voice does says "on this computer by default", which is all
            // there is to say while each it offers first is built in.
            let said = provider_name == "voice"
                && preferred.iter().all(|name| {
                    let kind = table
                        .get("engines")
                        .and_then(|all| all.get(name)?.get("kind"));
                    kind.and_then(Value::as_str)
                        .is_some_and(|kind| built_in("engines", kind))
                });
            if !ordered.is_empty() && !said {
                let ordered: Vec<String> = ordered.iter().copied().map(token).collect();
                notes.push(format!("default engine order: {}", ordered.join(", ")));
            }
        }
        if provider_name != "voice"
            && let Some(cache) = table.get("cache")
        {
            handled.insert("cache".to_owned());
            if let Some(path) = cache.as_str().filter(|path| !path.is_empty()) {
                notes.push(format!("caches transcripts in {}", token(path)));
            } else if !cache.is_string() {
                notes.push(format!("cache = {}", printable(&cache.to_string())));
            }
        }
    }

    let mut standard_services = BTreeSet::new();
    let mut standard_uses_keys = false;
    let mut custom_services = BTreeSet::new();
    let mut remote = When::Picked;
    // Command line -> when the first of the engines running it does.
    let mut commands: BTreeMap<String, When> = BTreeMap::new();
    // Until the user picks, voice uses what it prefers, then a model of the
    // app's, then anything that is not a service.
    // Only a model with no settings of its own is sure to be one.
    let model = |engine: &Value| {
        matches!(
            engine.get("kind").and_then(Value::as_str),
            Some("parakeet" | "tinyasr")
        ) && engine
            .as_object()
            .is_some_and(|all| all.keys().all(|key| matches!(&**key, "kind" | "title")))
    };
    let unpicked = if provider_name != "voice" {
        When::Picked
    } else if table
        .get("engines")
        .and_then(Value::as_object)
        .is_some_and(|all| all.values().any(model))
    {
        When::Fallback
    } else {
        When::Default
    };

    for section in ["engines", "voices"] {
        if section == "voices" && provider_name != "voice" {
            continue;
        }
        let Some(entries) = table.get(section).and_then(Value::as_object) else {
            continue;
        };
        handled.insert(section.to_owned());
        for (entry_name, entry) in entries {
            let Some(obj) = entry.as_object() else {
                notes.push(format!(
                    "{section}.{}: {}",
                    token(entry_name),
                    printable(&entry.to_string())
                ));
                continue;
            };
            let is_preferred = (section == "engines" && preferred.contains(entry_name.as_str()))
                || (provider_name == "voice" && entry_name == "local");
            let when = match section {
                _ if is_preferred => When::Default,
                "engines" => unpicked,
                _ => When::Picked,
            };
            let mut runs = |command: String| {
                let known = commands.entry(command).or_insert(when);
                *known = when.max(*known);
            };
            match obj.get("kind").and_then(Value::as_str) {
                Some(kind) if built_in(section, kind) => {},
                Some("remote") => {
                    // One with an address may be on this computer, which
                    // voice then uses unpicked too.
                    if is_preferred || obj.contains_key("url") {
                        remote = remote.max(when);
                    }
                    collect_remote(
                        obj,
                        &mut standard_services,
                        &mut standard_uses_keys,
                        &mut custom_services,
                    );
                },
                Some("sherpa") => {
                    if let Some(cmd) = sherpa_line(obj) {
                        runs(cmd);
                    } else {
                        notes.push(format!(
                            "{section}.{}: {}",
                            token(entry_name),
                            printable(&entry.to_string())
                        ));
                    }
                },
                Some("command") => {
                    let mut found = false;
                    for key in ["command", "words"] {
                        if let Some(cmd) = obj.get(key).and_then(command_line) {
                            runs(cmd);
                            found = true;
                        }
                    }
                    if !found {
                        notes.push(format!(
                            "{section}.{}: {}",
                            token(entry_name),
                            printable(&entry.to_string())
                        ));
                    }
                },
                _ => {
                    notes.push(format!(
                        "{section}.{}: {}",
                        token(entry_name),
                        printable(&entry.to_string())
                    ));
                },
            }
        }
    }

    let external_default =
        remote == When::Default || commands.values().any(|when| *when == When::Default);
    let mut targets: Vec<String> = standard_services.into_iter().collect();
    targets.extend(custom_services);
    if !targets.is_empty() {
        let pick = match (remote, targets.len() == 1) {
            (When::Default, true) => "Can run by default",
            (When::Default, false) => "Can run by default or if you pick one",
            (When::Fallback, true) => "If you pick it, or no built-in engine can run",
            (When::Fallback, false) => "If you pick one, or no built-in engine can run",
            (When::Picked, true) => "Only if you pick it",
            (When::Picked, false) => "Only if you pick one",
        };
        let payload = if provider_name == "voice" {
            "audio or text"
        } else {
            "audio"
        };
        let list = join_or(&targets);
        let keys = if standard_uses_keys {
            if targets.len() == 1 {
                " using its API key from your environment"
            } else {
                " using their API keys from your environment"
            }
        } else {
            ""
        };
        extra_rows.push(Ask::new(
            ("Use online speech services", "globe"),
            format!("{pick}: sends {payload} to {list}{keys}."),
        ));
    }

    for (cmd, when) in commands {
        let when = match when {
            When::Picked => "Only if you pick it",
            When::Fallback => "If you pick it, or no built-in engine can run",
            When::Default => "Can run by default",
        };
        extra_rows.push(Ask::new(
            ("Run a program", "terminal"),
            format!("{when}: runs {cmd} with your access."),
        ));
    }
    external_default
}

/// When an engine's program runs, the least of it first.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum When {
    Picked,
    /// Also when no engine built into the app can: not every build has them.
    Fallback,
    Default,
}

/// Whether an entry of `kind` in `section` is in the app or its system: it
/// takes no address and no command.
fn built_in(section: &str, kind: &str) -> bool {
    match section {
        "engines" => matches!(kind, "apple" | "parakeet" | "tinyasr"),
        _ => matches!(kind, "local" | "system"),
    }
}

/// Categorizes one `kind = "remote"` speech engine or voice, using only its
/// actual `provider`, `url`, and `key_env` (never its untrusted `title`).
fn collect_remote(
    obj: &Map<String, Value>,
    standard: &mut BTreeSet<String>,
    standard_uses_keys: &mut bool,
    custom: &mut BTreeSet<String>,
) {
    let text = |key: &str| {
        obj.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
    };
    let provider = text("provider");
    let url = text("url");
    let key_env = text("key_env");
    let known = provider.and_then(|id| SPEECH_SERVICES.iter().find(|(name, ..)| *name == id));

    if let Some((_, display, default_key)) = known
        && url.is_none()
        && (key_env.is_none() || key_env == Some(*default_key))
    {
        standard.insert((*display).to_owned());
        if key_env.is_some() {
            *standard_uses_keys = true;
        }
        return;
    }

    let base = match (known, provider, url) {
        (Some((_, display, _)), _, Some(url)) => format!("{display} via {}", token_url(url)),
        (Some((_, display, _)), _, None) => (*display).to_owned(),
        (None, Some(other), Some(url)) => format!("{} via {}", token(other), token_url(url)),
        (None, Some(other), None) => token(other),
        (None, None, Some(url)) => token_url(url),
        (None, None, None) => "a remote server".to_owned(),
    };
    let label = match key_env {
        Some(env) => format!("{base} (reading {})", token(env)),
        None => base,
    };
    custom.insert(label);
}

/// Formats a URL safely, keeping normal URL characters unquoted while quoting
/// anything with whitespace, quotes, or escaped characters.
fn token_url(url: &str) -> String {
    let safe = printable(url);
    let plain = !safe.is_empty()
        && safe == url
        && !safe
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\' | ',' | ';' | '(' | ')'));
    if plain {
        safe
    } else {
        format!("{safe:?}")
    }
}

/// Formats a `kind = "sherpa"` engine's command (`command`, defaulting to
/// `sherpa-onnx-offline`) and model folder (`model`). Returns `None` if either
/// field has an unexpected non-string type so the caller falls back to raw text.
fn sherpa_line(obj: &Map<String, Value>) -> Option<String> {
    let program = match obj.get("command") {
        None => "sherpa-onnx-offline",
        Some(value) => value.as_str()?.trim(),
    };
    let program = if program.is_empty() {
        "sherpa-onnx-offline"
    } else {
        program
    };
    let model = match obj.get("model") {
        None => None,
        Some(value) => {
            let text = value.as_str()?.trim();
            (!text.is_empty()).then_some(text)
        },
    };
    match model {
        Some(model) => Some(format!("{} (model: {})", token(program), token(model))),
        None => Some(token(program)),
    }
}

/// Formats a command array safely for display, quoting any argument that is
/// empty or contains whitespace, quotes, or escaped characters so argument
/// boundaries remain unambiguous.
fn command_line(value: &Value) -> Option<String> {
    let words = value.as_array()?;
    if words.is_empty() {
        return None;
    }
    let mut parts = Vec::with_capacity(words.len());
    for word in words {
        let word = word.as_str()?;
        let safe = printable(word);
        let needs_quotes = safe.is_empty()
            || safe != word
            || safe
                .chars()
                .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'));
        if needs_quotes {
            parts.push(format!("{safe:?}"));
        } else {
            parts.push(safe);
        }
    }
    Some(parts.join(" "))
}
