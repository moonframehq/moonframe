//! The request that has a piece of text read aloud, with each service's
//! quickest model, and what its answer holds.

use {
    super::{SpeechAccount, SpeechProvider, VoiceChoice, gemini},
    crate::{Error, HttpRequest, address::join},
    serde_json::{Value, json},
};

/// The most bytes of text one request carries.
pub const MAX_TEXT: usize = 8000;

/// What a speech answer's body holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeechAnswer {
    Mp3,
    /// Bare 16-bit mono samples at this rate, which start sooner than MP3:
    /// put [`crate::wav::header`] before them to play them as WAV.
    Pcm(u32),
    /// A WAV with the service's own header.
    Wav,
    /// Gemini's server-sent events, read with [`gemini::Events`].
    Events,
}

/// A speech request and what its answer will hold.
#[derive(Clone, Debug)]
pub struct SpeechRequest {
    pub http: HttpRequest,
    pub answer: SpeechAnswer,
}

/// The request reading `text` aloud with `account`.
pub fn request(account: &SpeechAccount, text: &str) -> Result<SpeechRequest, Error> {
    if !account.valid() {
        return Err(Error::InvalidAccount);
    }
    if text.trim().is_empty() || text.len() > MAX_TEXT {
        return Err(Error::TextLength { max: MAX_TEXT });
    }
    let voice = account.voice.as_str();
    let key = account.key.expose();
    let (http, answer) = match account.provider {
        SpeechProvider::ElevenLabs => (
            HttpRequest::json(
                format!("https://api.elevenlabs.io/v1/text-to-speech/{voice}/stream"),
                &json!({ "text": text, "model_id": "eleven_flash_v2_5" }),
            )?
            .header("xi-api-key", key),
            SpeechAnswer::Mp3,
        ),
        SpeechProvider::OpenAI => (
            HttpRequest::json(
                "https://api.openai.com/v1/audio/speech",
                &json!({
                    "input": text, "voice": voice, "model": "gpt-4o-mini-tts",
                    "response_format": "pcm",
                }),
            )?
            .bearer(key),
            SpeechAnswer::Pcm(24_000),
        ),
        SpeechProvider::OpenRouter => (
            HttpRequest::json(
                "https://openrouter.ai/api/v1/audio/speech",
                &json!({
                    "input": text, "voice": voice,
                    "model": "mistralai/voxtral-mini-tts-2603", "response_format": "mp3",
                }),
            )?
            .bearer(key),
            SpeechAnswer::Mp3,
        ),
        // WAV, not MP3: a server of the user's choosing answers with what it
        // implements, and stricter ones refuse the MP3 OpenAI defaults to.
        SpeechProvider::Custom => {
            let base = account.base().ok_or(Error::InvalidAccount)?;
            (
                HttpRequest::json(
                    join(&base, "audio/speech").as_str(),
                    &json!({
                        "input": text, "voice": voice, "model": account.model(),
                        "response_format": "wav",
                    }),
                )?
                .bearer(key),
                SpeechAnswer::Wav,
            )
        },
        SpeechProvider::Deepgram => {
            let mut url = url::Url::parse("https://api.deepgram.com/v1/speak")
                .map_err(|_| Error::InvalidAccount)?;
            url.query_pairs_mut()
                .append_pair("encoding", "linear16")
                .append_pair("container", "none")
                .append_pair("sample_rate", "24000")
                .append_pair("model", voice);
            (
                HttpRequest::json(url.as_str(), &json!({ "text": text }))?
                    .header("Authorization", format!("Token {key}")),
                SpeechAnswer::Pcm(24_000),
            )
        },
        SpeechProvider::Gemini => {
            let (url, body) = gemini::request(voice, text);
            (
                HttpRequest::json(url, &body)?.header("x-goog-api-key", key),
                SpeechAnswer::Events,
            )
        },
    };
    Ok(SpeechRequest { http, answer })
}

/// The request listing the voices of the ElevenLabs account with `key`:
/// read its answer with [`elevenlabs_voices`].
pub fn elevenlabs_voices_request(key: &crate::ApiKey) -> Result<HttpRequest, Error> {
    if !key.valid() {
        return Err(Error::InvalidAccount);
    }
    Ok(
        HttpRequest::get("https://api.elevenlabs.io/v2/voices?page_size=100")
            .header("xi-api-key", key.expose()),
    )
}

/// The voices in an answer to [`elevenlabs_voices_request`], at most 100.
pub fn elevenlabs_voices(body: &[u8]) -> Result<Vec<VoiceChoice>, Error> {
    let page: Value = serde_json::from_slice(body)?;
    Ok(page
        .get("voices")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|voice| {
            let id = voice.get("voice_id")?.as_str()?;
            let name = voice.get("name").and_then(Value::as_str).unwrap_or(id);
            (!id.is_empty()).then(|| VoiceChoice::new(id, name))
        })
        .take(100)
        .collect())
}
