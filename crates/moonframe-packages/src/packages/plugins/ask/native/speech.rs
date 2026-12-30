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
pub(super) fn collect(
    provider_name: &str,
    table: &Map<String, Value>,
    handled: &mut BTreeSet<String>,
    notes: &mut Vec<String>,
    extra_rows: &mut Vec<Ask>,
) {
    let mut preferred = BTreeSet::new();
    if matches!(provider_name, "speech" | "voice" | "words") {
        if let Some(list) = table.get("prefer").and_then(Value::as_array)
            && list.iter().all(Value::is_string)
        {
            handled.insert("prefer".to_owned());
            let ordered: Vec<String> = list
                .iter()
                .filter_map(Value::as_str)
                .map(|name| {
                    preferred.insert(name.to_owned());
                    token(name)
                })
                .collect();
            // Talking with a chat, one that runs here is what the row above
            // says already.
            let here = provider_name == "voice"
                && list.iter().filter_map(Value::as_str).all(|name| {
                    let engine = table.get("engines").and_then(|engines| engines.get(name));
                    engine.is_some_and(runs_here)
                });
            if !ordered.is_empty() && !here {
                notes.push(format!("default engine order: {}", ordered.join(", ")));
            }
        }
        if let Some(cache) = table.get("cache") {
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
    let mut remote_preferred = false;
    // Command line -> whether at least one engine running it is in `prefer`.
    let mut commands: BTreeMap<String, bool> = BTreeMap::new();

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
            let is_preferred = (section == "engines" && preferred.contains(entry_name))
                || (provider_name == "voice" && entry_name == "local");
            match obj.get("kind").and_then(Value::as_str) {
                Some("apple" | "local" | "system") => {},
                Some("parakeet" | "tinyasr") if runs_here(entry) => {},
                Some("remote") => {
                    remote_preferred |= is_preferred;
                    collect_remote(
                        obj,
                        &mut standard_services,
                        &mut standard_uses_keys,
                        &mut custom_services,
                    );
                },
                Some("sherpa") => {
                    if let Some(cmd) = sherpa_line(obj) {
                        let entry = commands.entry(cmd).or_insert(false);
                        *entry |= is_preferred;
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
                            let entry = commands.entry(cmd).or_insert(false);
                            *entry |= is_preferred;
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

    let mut targets: Vec<String> = standard_services.into_iter().collect();
    targets.extend(custom_services);
    if !targets.is_empty() {
        let pick = match (remote_preferred, targets.len() == 1) {
            (true, true) => "Can run by default",
            (true, false) => "Can run by default or if you pick one",
            (false, true) => "Only if you pick it",
            (false, false) => "Only if you pick one",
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

    for (cmd, is_preferred) in commands {
        let when = if is_preferred {
            "Can run by default"
        } else {
            "Only if you pick it"
        };
        extra_rows.push(Ask::new(
            ("Run a program", "terminal"),
            format!("{when}: runs {cmd} with your access."),
        ));
    }
}

/// Whether an engine is one of the app's own that hear on this computer, with
/// no setting that may say otherwise.
fn runs_here(engine: &Value) -> bool {
    let local = matches!(
        engine.get("kind").and_then(Value::as_str),
        Some("apple" | "parakeet" | "tinyasr")
    );
    let known = |key: &String| matches!(key.as_str(), "kind" | "languages" | "title");
    local
        && engine
            .as_object()
            .is_some_and(|engine| engine.keys().all(known))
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
