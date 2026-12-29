//! What an OpenAI-compatible service offers: which of its models speak or
//! write down speech (`GET {base}/models`), and which voices it lists
//! (`GET {base}/audio/voices`). A settings page offers what the server
//! serves instead of names that come back as errors.

use {
    crate::{ApiKey, Error, HttpRequest, address::join, tts::VoiceChoice},
    serde_json::Value,
    std::collections::HashSet,
};

/// The most of a listing worth reading: lists are small, this bounds a
/// service answering with far more.
pub const LIST_LIMIT: u64 = 2 * 1024 * 1024;
/// The most voices kept from one listing.
pub const MAX_VOICES: usize = 100;

/// Markers a model's name or metadata carries when it speaks.
const SPEECH: [&str; 4] = ["tts", "text-to-speech", "speak", "kokoro"];
/// Markers a model's name or metadata carries when it writes speech down.
const TRANSCRIBE: [&str; 8] = [
    "transcri",
    "whisper",
    "speech-to-text",
    "stt",
    "asr",
    "parakeet",
    "canary",
    "voxtral",
];

/// One model the service lists, and what it can do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundModel {
    pub id: String,
    pub speech: bool,
    pub transcribe: bool,
}

/// The request listing the models at `base`, with `key` as a bearer token
/// when there is one.
pub fn models_request(base: &url::Url, key: &ApiKey) -> HttpRequest {
    HttpRequest::get(join(base, "models").as_str()).bearer(key.expose())
}

/// The request listing the voices at `base`, narrowed to `model` when one
/// is named: a voice of another model can fail to speak.
pub fn voices_request(base: &url::Url, key: &ApiKey, model: Option<&str>) -> HttpRequest {
    let mut url = join(base, "audio/voices");
    if let Some(model) = model.map(str::trim).filter(|model| !model.is_empty()) {
        url.query_pairs_mut().append_pair("model", model);
    }
    HttpRequest::get(url.as_str()).bearer(key.expose())
}

/// The models in an answer to [`models_request`] (`{ "data": [...] }`).
pub fn parse_models(body: &[u8]) -> Result<Vec<FoundModel>, Error> {
    let page: Value = serde_json::from_slice(body)?;
    Ok(page
        .get("data")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(classify)
        .collect())
}

/// Reads one listed model and decides what it can do, from what the service
/// says of it in its metadata, else from its name.
pub fn classify(model: &Value) -> Option<FoundModel> {
    let id = model.get("id")?.as_str()?;
    if id.is_empty() {
        return None;
    }
    let mut meta = String::new();
    for (key, value) in model.as_object()? {
        if key != "id" {
            meta.push(' ');
            meta.push_str(key);
            collect_strings(value, &mut meta);
        }
    }
    let meta = meta.to_lowercase();
    let name = id.to_lowercase();
    let speech = has(&meta, &SPEECH) || has(&name, &SPEECH);
    // Voxtral is a family: one that speaks says so in its name.
    let speaks_only = name.contains("voxtral") && has(&name, &SPEECH);
    Some(FoundModel {
        id: id.to_owned(),
        speech,
        transcribe: !speaks_only && (has(&meta, &TRANSCRIBE) || has(&name, &TRANSCRIBE)),
    })
}

fn has(text: &str, markers: &[&str]) -> bool {
    markers.iter().any(|marker| text.contains(marker))
}

/// Appends every string in `value`, keys included, so metadata in any shape
/// can be searched for a marker.
fn collect_strings(value: &Value, out: &mut String) {
    match value {
        Value::String(text) => {
            out.push(' ');
            out.push_str(text);
        },
        Value::Array(items) => items.iter().for_each(|item| collect_strings(item, out)),
        Value::Object(map) => {
            for (key, value) in map {
                out.push(' ');
                out.push_str(key);
                collect_strings(value, out);
            }
        },
        _ => {},
    }
}

/// Reads a voices listing in the shapes services use: bare names, or objects
/// with `voice_id` or `id` and a `name`, under `data` or `voices`. Each voice
/// once, at most [`MAX_VOICES`]; anything unreadable lists none.
pub fn parse_voices(body: &[u8]) -> Vec<VoiceChoice> {
    let Ok(page) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    let list = |key: &str| {
        page.get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let mut seen = HashSet::new();
    list("data")
        .into_iter()
        .chain(list("voices"))
        .filter_map(|entry| {
            if let Some(name) = entry.as_str() {
                return (!name.is_empty()).then(|| VoiceChoice::new(name, name));
            }
            let id = entry
                .get("voice_id")
                .or_else(|| entry.get("id"))?
                .as_str()?;
            if id.is_empty() {
                return None;
            }
            let name = entry.get("name").and_then(Value::as_str).unwrap_or(id);
            Some(VoiceChoice::new(id, name))
        })
        .filter(|choice| seen.insert(choice.voice_id.clone()))
        .take(MAX_VOICES)
        .collect()
}
