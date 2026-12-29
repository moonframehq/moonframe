//! Speech and voice native provider settings (`voice`, `speech`, `words`):
//! summarizes remote speech services and local commands into dedicated
//! plain-English [`Ask`] rows without trusting plugin-authored labels.

use {
    super::{Ask, join_or, printable},
    serde_json::{Map, Value},
    std::collections::BTreeSet,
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
/// for online services and local commands, preserving unrecognized entries.
pub(super) fn collect(
    provider_name: &str,
    table: &Map<String, Value>,
    handled: &mut BTreeSet<String>,
    notes: &mut Vec<String>,
    extra_rows: &mut Vec<Ask>,
) {
    let mut standard_services = BTreeSet::new();
    let mut standard_uses_keys = false;
    let mut custom_services = BTreeSet::new();
    let mut commands = BTreeSet::new();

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
                    printable(entry_name),
                    printable(&entry.to_string())
                ));
                continue;
            };
            match obj.get("kind").and_then(Value::as_str) {
                Some("apple" | "local" | "system") => {},
                Some("remote") => {
                    collect_remote(
                        obj,
                        &mut standard_services,
                        &mut standard_uses_keys,
                        &mut custom_services,
                    );
                },
                Some("command") => {
                    let mut found = false;
                    for key in ["command", "words"] {
                        if let Some(cmd) = obj.get(key).and_then(command_line) {
                            commands.insert(cmd);
                            found = true;
                        }
                    }
                    if !found {
                        notes.push(format!(
                            "{section}.{}: {}",
                            printable(entry_name),
                            printable(&entry.to_string())
                        ));
                    }
                },
                _ => {
                    notes.push(format!(
                        "{section}.{}: {}",
                        printable(entry_name),
                        printable(&entry.to_string())
                    ));
                },
            }
        }
    }

    // Benign configuration keys on `speech` and `words`.
    if matches!(provider_name, "speech" | "words") {
        for benign in ["prefer", "max_seconds", "max_hours"] {
            if table.contains_key(benign) {
                handled.insert(benign.to_owned());
            }
        }
        if let Some(cache) = table.get("cache") {
            handled.insert("cache".to_owned());
            if let Some(path) = cache.as_str().filter(|path| !path.is_empty()) {
                notes.push(format!("caches transcripts in {}", printable(path)));
            } else if !cache.is_string() {
                notes.push(format!("cache = {}", printable(&cache.to_string())));
            }
        }
    }

    let mut targets: Vec<String> = standard_services.into_iter().collect();
    targets.extend(custom_services);
    if !targets.is_empty() {
        let pick = if targets.len() == 1 {
            "Only if you pick it"
        } else {
            "Only if you pick one"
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

    for cmd in commands {
        extra_rows.push(Ask::new(
            ("Run a program", "terminal"),
            format!("Only if you pick it: runs {cmd} with your access."),
        ));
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
        (Some((_, display, _)), _, Some(url)) => format!("{display} via {}", printable(url)),
        (Some((_, display, _)), _, None) => (*display).to_owned(),
        (None, Some(other), Some(url)) => {
            format!("{} via {}", printable(other), printable(url))
        },
        (None, Some(other), None) => printable(other),
        (None, None, Some(url)) => printable(url),
        (None, None, None) => "a remote server".to_owned(),
    };
    let label = match key_env {
        Some(env) => format!("{base} (reading {})", printable(env)),
        None => base,
    };
    custom.insert(label);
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
