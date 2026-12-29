//! Google Cloud Text-to-Speech, with an API key of a Google Cloud project that
//! has it turned on. Its Chirp 3 HD voices each speak every language, so one
//! is picked by its name alone and the language says the rest.

use {
    crate::{
        ApiKey, Error, HttpRequest,
        tts::{MAX_TEXT, VoiceChoice},
    },
    base64::{Engine, engine::general_purpose::STANDARD},
    serde_json::{Value, json},
};

const ADDRESS: &str = "https://texttospeech.googleapis.com/v1/text:synthesize";
/// The voices, the one to start with first.
const VOICES: [&str; 8] = [
    "Aoede", "Charon", "Fenrir", "Kore", "Leda", "Orus", "Puck", "Zephyr",
];
/// The locale a language is read in, where it is not its code twice (`fr-FR`).
const LOCALES: &[(&str, &str)] = &[
    ("ar", "ar-XA"),
    ("bn", "bn-IN"),
    ("cs", "cs-CZ"),
    ("da", "da-DK"),
    ("el", "el-GR"),
    ("en", "en-US"),
    ("et", "et-EE"),
    ("hi", "hi-IN"),
    ("ja", "ja-JP"),
    ("ko", "ko-KR"),
    ("pt", "pt-BR"),
    ("sl", "sl-SI"),
    ("sv", "sv-SE"),
    ("uk", "uk-UA"),
    ("vi", "vi-VN"),
    ("zh", "cmn-CN"),
];

pub fn voices() -> Vec<VoiceChoice> {
    VOICES
        .iter()
        .map(|name| VoiceChoice::new(*name, *name))
        .collect()
}

fn locale(language: &str) -> String {
    if language.contains('-') {
        return language.to_owned();
    }
    let known = LOCALES.iter().find(|(code, _)| *code == language);
    match known {
        Some((_, locale)) => (*locale).to_owned(),
        None => format!("{language}-{}", language.to_uppercase()),
    }
}

/// The request reading `text`, as a WAV file in JSON (see [`sound`]). `speed`
/// is 1 for the voice's own.
pub fn request(
    key: &ApiKey,
    text: &str,
    voice: &str,
    language: &str,
    speed: f32,
) -> Result<HttpRequest, Error> {
    if text.trim().is_empty() {
        return Err(Error::TextLength { max: MAX_TEXT });
    }
    if !key.valid() {
        return Err(Error::InvalidAccount);
    }
    let voice = if voice.is_empty() {
        VOICES[0]
    } else {
        voice
    };
    let locale = locale(if language.is_empty() {
        "en"
    } else {
        language
    });
    let body = json!({
        "input": { "text": text },
        "voice": { "languageCode": locale, "name": format!("{locale}-Chirp3-HD-{voice}") },
        "audioConfig": {
            "audioEncoding": "LINEAR16",
            "speakingRate": (f64::from(speed.clamp(0.25, 2.0)) * 100.0).round() / 100.0,
        },
    });
    Ok(HttpRequest::json(ADDRESS, &body)?.header("x-goog-api-key", key.expose()))
}

/// The WAV file in an answer to [`request`].
pub fn sound(body: &[u8]) -> Result<Vec<u8>, Error> {
    let answer: Value = serde_json::from_slice(body)?;
    let sound = answer.get("audioContent").and_then(Value::as_str);
    Ok(STANDARD.decode(sound.unwrap_or_default())?)
}
