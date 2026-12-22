//! The request that sends a recording to each service, and the text in its
//! answer.

use {
    super::{TranscriptionAccount, TranscriptionProvider},
    crate::{Error, HttpRequest, Multipart, Wav, address::join},
    base64::{Engine, engine::general_purpose::STANDARD},
    serde_json::{Value, json},
};

/// The most bytes of a `prompt` sent; more is cut at a character.
pub const MAX_PROMPT: usize = 512;

/// What a request says besides the recording.
#[derive(Clone, Copy, Debug, Default)]
pub struct TranscriptionOptions<'a> {
    /// A language code, overriding the account's; `None` uses the account's,
    /// or lets the service find it.
    pub language: Option<&'a str>,
    /// Words to expect (names, terms), for services that
    /// [take one](TranscriptionProvider::takes_prompt).
    pub prompt: Option<&'a str>,
}

/// The request transcribing `wav`, the bytes of a 16-bit mono PCM WAV file,
/// separating form fields with `boundary` (see [`crate::boundary`]). Only
/// Google's request reads the file; the others send it as it is.
pub fn request(
    account: &TranscriptionAccount,
    wav: &[u8],
    options: &TranscriptionOptions,
    boundary: &str,
) -> Result<HttpRequest, Error> {
    if !account.valid() {
        return Err(Error::InvalidAccount);
    }
    let base = account.base().ok_or(Error::InvalidAccount)?;
    let url = join(&base, account.provider.path());
    let key = account.key.expose();
    let model = account.model.trim();
    let language = options
        .language
        .map(str::trim)
        .filter(|code| !code.is_empty())
        .or_else(|| account.language());
    if language.is_some_and(|code| !crate::valid_language(code)) {
        return Err(Error::InvalidAccount);
    }
    let prompt = options
        .prompt
        .map(str::trim)
        .filter(|text| !text.is_empty() && account.provider.takes_prompt())
        .map(|text| cut(text, MAX_PROMPT));
    Ok(match account.provider {
        TranscriptionProvider::OpenAI
        | TranscriptionProvider::Groq
        | TranscriptionProvider::Mistral
        | TranscriptionProvider::Compatible => {
            let mut form = Multipart::new(boundary);
            form.text("model", model);
            if let Some(language) = language {
                form.text("language", language);
            }
            if let Some(prompt) = prompt {
                form.text("prompt", prompt);
            }
            form.text("response_format", "json");
            form.file("file", "speech.wav", "audio/wav", wav);
            form.post(url.as_str()).bearer(key)
        },
        TranscriptionProvider::ElevenLabs => {
            let mut form = Multipart::new(boundary);
            form.text("model_id", model);
            if let Some(language) = language {
                form.text("language_code", language);
            }
            form.file("file", "speech.wav", "audio/wav", wav);
            form.post(url.as_str()).header("xi-api-key", key)
        },
        TranscriptionProvider::Deepgram => {
            let mut url = url;
            url.query_pairs_mut()
                .append_pair("model", model)
                .append_pair("smart_format", "true")
                .extend_pairs(language.map(|language| ("language", language)));
            HttpRequest::post(url.as_str(), wav.to_vec())
                .header("Authorization", format!("Token {key}"))
                .header("Content-Type", "audio/wav")
        },
        // The key goes in a header, never in the address, which logs keep.
        TranscriptionProvider::Google => {
            let audio = Wav::parse(wav)?;
            HttpRequest::json(
                url.as_str(),
                &json!({
                    "config": {
                        "encoding": "LINEAR16",
                        "sampleRateHertz": audio.rate,
                        "languageCode": language.unwrap_or("en-US"),
                        "enableAutomaticPunctuation": true,
                        "model": model,
                    },
                    "audio": { "content": STANDARD.encode(audio.pcm()) },
                }),
            )?
            .header("X-Goog-Api-Key", key)
        },
    })
}

/// The words in a successful answer from `provider`, trimmed.
pub fn text(provider: TranscriptionProvider, body: &[u8]) -> Result<String, Error> {
    let json: Value = serde_json::from_slice(body)?;
    let text = match provider {
        TranscriptionProvider::OpenAI
        | TranscriptionProvider::Groq
        | TranscriptionProvider::Mistral
        | TranscriptionProvider::Compatible
        | TranscriptionProvider::ElevenLabs => {
            json.get("text").and_then(Value::as_str).map(str::to_owned)
        },
        TranscriptionProvider::Deepgram => json
            .pointer("/results/channels/0/alternatives/0/transcript")
            .and_then(Value::as_str)
            .map(str::to_owned),
        // No `results` at all is Google's answer to silence.
        TranscriptionProvider::Google => json.is_object().then(|| {
            json.get("results")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|result| {
                    result
                        .pointer("/alternatives/0/transcript")
                        .and_then(Value::as_str)
                })
                .map(str::trim)
                .filter(|piece| !piece.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        }),
    };
    Ok(text.ok_or(Error::NoText)?.trim().to_owned())
}

/// `text` cut to at most `max` bytes, at a character.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}
