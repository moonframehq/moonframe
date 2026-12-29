//! Cloud voice services through [`moonframe_voice_core`]: its requests sent
//! with ureq, off the caller's thread only if the caller is off it, and
//! stopped by a [`Cancel`]. The `remote` engine transcribes with them, and an
//! app embedding this crate (Sheprd) can call them itself: [`transcribe`],
//! [`speak`], [`models`], [`voices`], or register a [`CloudEngine`].

use {
    crate::engine::{Cancel, SpeechEngine},
    moonframe_voice_core::{
        self as voice, ApiKey, HttpRequest, Method,
        discover::{self, FoundModel},
        stt::{self, TranscriptionAccount, TranscriptionOptions},
        tts::{self, SpeechAccount, SpeechAnswer, VoiceChoice, gemini},
    },
    std::{
        hash::{BuildHasher, RandomState},
        path::Path,
        time::Duration,
    },
    ureq::Agent,
};

/// The longest a request may take, upload included.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The most of a transcription answer read.
const MAX_ANSWER: u64 = 1024 * 1024;
/// The most of a refusal read.
const MAX_REFUSAL: u64 = 16 * 1024;
/// The most of a speech answer read: minutes of MP3, or of PCM at 24 kHz.
pub(crate) const MAX_SPEECH: u64 = 32 * 1024 * 1024;

/// Why a cloud request gave nothing.
#[derive(Debug, thiserror::Error)]
pub enum CloudError {
    #[error("Cancelled")]
    Cancelled,
    /// The account, the audio or the answer, as the core read them.
    #[error(transparent)]
    Voice(#[from] voice::Error),
    #[error("Could not reach the speech service: {0}")]
    Unreachable(#[from] ureq::Error),
    /// The service said no; `message` is its own words, when it gave any.
    #[error("{}", refused(*status, message.as_deref()))]
    Refused {
        status: u16,
        message: Option<String>,
    },
    #[error("Could not read the take: {0}")]
    Take(#[from] std::io::Error),
}

fn refused(status: u16, message: Option<&str>) -> String {
    match message {
        Some(message) => format!("The speech service refused ({status}): {message}"),
        None => format!("The speech service refused ({status})"),
    }
}

/// A successful answer's body.
struct Answer(Vec<u8>);

/// Sends `request` with an agent of its own that `cancel` shuts down, and
/// reads at most `limit` bytes of a successful answer.
fn send(request: &HttpRequest, cancel: &Cancel, limit: u64) -> Result<Answer, CloudError> {
    fetch(request, cancel, limit, TIMEOUT).map(Answer)
}

/// The body of the answer to `request`, given up on after `timeout`.
pub(crate) fn fetch(
    request: &HttpRequest,
    cancel: &Cancel,
    limit: u64,
    timeout: Duration,
) -> Result<Vec<u8>, CloudError> {
    if cancel.is_set() {
        return Err(CloudError::Cancelled);
    }
    let agent: Agent = Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        // A redirect would carry the key elsewhere.
        .max_redirects(0)
        .build()
        .into();
    cancel.http(&agent).map_err(|_| CloudError::Cancelled)?;
    let sent = match request.method {
        Method::Get => {
            let mut builder = agent.get(&request.url);
            for (name, value) in &request.headers {
                builder = builder.header(*name, value);
            }
            builder.call()
        },
        Method::Post => {
            let mut builder = agent.post(&request.url);
            for (name, value) in &request.headers {
                builder = builder.header(*name, value);
            }
            builder.send(&request.body[..])
        },
    };
    let mut response = sent.map_err(|error| stopped(cancel, error.into()))?;
    let status = response.status();
    let ok = status.is_success();
    let body = response
        .body_mut()
        .with_config()
        .limit(if ok {
            limit
        } else {
            MAX_REFUSAL
        })
        .read_to_vec()
        .map_err(|error| stopped(cancel, error.into()));
    if cancel.is_set() {
        return Err(CloudError::Cancelled);
    }
    if !ok {
        return Err(CloudError::Refused {
            status: status.as_u16(),
            message: body.ok().and_then(|body| voice::refusal_message(&body)),
        });
    }
    body
}

/// A failure that was the user cancelling reads as that.
fn stopped(cancel: &Cancel, error: CloudError) -> CloudError {
    if cancel.is_set() {
        CloudError::Cancelled
    } else {
        error
    }
}

/// A multipart boundary no take is likely to hold.
pub(crate) fn boundary() -> String {
    let random: Vec<u8> = (0..2)
        .flat_map(|_| {
            RandomState::new()
                .hash_one(std::time::SystemTime::now())
                .to_le_bytes()
        })
        .collect();
    voice::boundary(&random)
}

/// The words in `wav` (the bytes of a 16-bit mono WAV file) as `account`'s
/// service hears them. Blocks until it answers, it fails, or `cancel` is
/// set.
pub fn transcribe(
    account: &TranscriptionAccount,
    wav: &[u8],
    options: &TranscriptionOptions,
    cancel: &Cancel,
) -> Result<String, CloudError> {
    let request = stt::request(account, wav, options, &boundary())?;
    let Answer(body) = send(&request, cancel, MAX_ANSWER)?;
    Ok(stt::text(account.provider, &body)?)
}

/// `text` read aloud by `account`'s voice: the whole answer, and what it
/// holds. Gemini's events come back as one WAV file.
pub fn speak(
    account: &SpeechAccount,
    text: &str,
    cancel: &Cancel,
) -> Result<(SpeechAnswer, Vec<u8>), CloudError> {
    let speech = tts::request(account, text)?;
    let limit = match speech.answer {
        SpeechAnswer::Events => gemini::LIMIT,
        _ => MAX_SPEECH,
    };
    let Answer(body) = send(&speech.http, cancel, limit)?;
    if speech.answer != SpeechAnswer::Events {
        return Ok((speech.answer, body));
    }
    let mut events = gemini::Events::default();
    let mut wav = Vec::new();
    for line in String::from_utf8_lossy(&body).lines() {
        wav.extend(events.line(line)?);
    }
    Ok((SpeechAnswer::Wav, wav))
}

/// The models an OpenAI-compatible service at `base` lists.
pub fn models(
    base: &voice::url::Url,
    key: &ApiKey,
    cancel: &Cancel,
) -> Result<Vec<FoundModel>, CloudError> {
    let Answer(body) = send(
        &discover::models_request(base, key),
        cancel,
        discover::LIST_LIMIT,
    )?;
    Ok(discover::parse_models(&body)?)
}

/// The voices an OpenAI-compatible service at `base` lists, for `model`
/// when one is named.
pub fn voices(
    base: &voice::url::Url,
    key: &ApiKey,
    model: Option<&str>,
    cancel: &Cancel,
) -> Result<Vec<VoiceChoice>, CloudError> {
    let request = discover::voices_request(base, key, model);
    let Answer(body) = send(&request, cancel, discover::LIST_LIMIT)?;
    Ok(discover::parse_voices(&body))
}

/// A transcription account as an engine the app registers itself
/// (`Moonframe::speech_engine`), beside the settings' own.
#[derive(Clone, Debug)]
pub struct CloudEngine {
    account: TranscriptionAccount,
    prompt: Option<String>,
}

impl CloudEngine {
    pub fn new(account: TranscriptionAccount) -> Self {
        Self {
            account,
            prompt: None,
        }
    }

    /// Words to expect, for services that take them.
    pub fn with_prompt(mut self, prompt: impl Into<String>) -> Self {
        self.prompt = Some(prompt.into());
        self
    }

    pub fn account(&self) -> &TranscriptionAccount {
        &self.account
    }
}

impl SpeechEngine for CloudEngine {
    fn status(&self) -> Result<(), String> {
        if !self.account.valid() {
            return Err(format!(
                "Check the {} account's key, model, language and address",
                self.account.provider.name()
            ));
        }
        if self.account.provider.is_realtime(&self.account.model) {
            return Err(format!(
                "{} streams in real time: pick a model that takes a recording",
                self.account.model
            ));
        }
        Ok(())
    }

    fn transcribe(&self, wav: &Path, cancel: &Cancel) -> Result<String, String> {
        let bytes = std::fs::read(wav).map_err(|error| CloudError::Take(error).to_string())?;
        let options = TranscriptionOptions {
            language: None,
            prompt: self.prompt.as_deref(),
        };
        transcribe(&self.account, &bytes, &options, cancel).map_err(|error| error.to_string())
    }

    /// A server of the user's own on this machine keeps the voice here.
    fn remote(&self) -> bool {
        !self
            .account
            .address
            .as_deref()
            .and_then(|address| voice::service_base(address, voice::LocalHttp::Loopback))
            .is_some_and(|base| base.host_str().is_some_and(voice::loopback_host))
    }
}
