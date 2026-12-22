//! Speech to text: the services that write down what was said, the account
//! naming one, the request carrying a recording ([`request`]) and the text
//! in its answer ([`text`]).

mod request;

pub use request::{MAX_PROMPT, TranscriptionOptions, request, text};

use {
    crate::{ApiKey, LocalHttp, service_base, valid_language, valid_model},
    serde::{Deserialize, Serialize},
};

/// A service that turns speech into text. The names match the phone's and
/// Moltis's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TranscriptionProvider {
    OpenAI,
    Groq,
    Deepgram,
    ElevenLabs,
    Mistral,
    Google,
    /// Any service with OpenAI's transcription API at its own address, such
    /// as a whisper server on the user's machine.
    Compatible,
}

impl TranscriptionProvider {
    /// Every one, in the order a picker lists them.
    pub const ALL: &'static [Self] = &[
        Self::OpenAI,
        Self::Groq,
        Self::Deepgram,
        Self::ElevenLabs,
        Self::Mistral,
        Self::Google,
        Self::Compatible,
    ];

    /// Its name for people.
    pub fn name(self) -> &'static str {
        match self {
            Self::OpenAI => "OpenAI",
            Self::Groq => "Groq",
            Self::Deepgram => "Deepgram",
            Self::ElevenLabs => "ElevenLabs",
            Self::Mistral => "Mistral",
            Self::Google => "Google Cloud",
            Self::Compatible => "OpenAI-compatible",
        }
    }

    /// Its name in settings and JSON, as serde writes it.
    pub fn id(self) -> &'static str {
        match self {
            Self::OpenAI => "openai",
            Self::Groq => "groq",
            Self::Deepgram => "deepgram",
            Self::ElevenLabs => "elevenlabs",
            Self::Mistral => "mistral",
            Self::Google => "google",
            Self::Compatible => "compatible",
        }
    }

    /// The one with the settings name `id`, ignoring case.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|provider| provider.id().eq_ignore_ascii_case(id.trim()))
    }

    /// The model an account naming none asks for.
    pub fn default_model(self) -> &'static str {
        match self {
            Self::OpenAI => "gpt-4o-mini-transcribe",
            Self::Groq => "whisper-large-v3-turbo",
            Self::Deepgram => "nova-3",
            Self::ElevenLabs => "scribe_v2",
            Self::Mistral => "voxtral-mini-latest",
            Self::Google => "latest_long",
            Self::Compatible => "whisper-1",
        }
    }

    /// Suggested models, the default first.
    pub fn model_choices(self) -> &'static [&'static str] {
        match self {
            Self::OpenAI => &["gpt-4o-mini-transcribe", "gpt-4o-transcribe", "whisper-1"],
            Self::Groq => &["whisper-large-v3-turbo", "whisper-large-v3"],
            Self::Deepgram => &["nova-3", "nova-2"],
            Self::ElevenLabs => &["scribe_v2", "scribe_v1"],
            Self::Mistral => &["voxtral-mini-latest"],
            Self::Google => &["latest_long", "latest_short"],
            Self::Compatible => &["whisper-1"],
        }
    }

    /// Models of this service that stream in real time rather than take a
    /// recording: a recording sent to one fails, so settings warn of them.
    pub fn realtime_models(self) -> &'static [&'static str] {
        match self {
            Self::OpenAI => &[
                "gpt-realtime-2",
                "gpt-realtime-translate",
                "gpt-realtime-whisper",
            ],
            _ => &[],
        }
    }

    /// Whether `model` is one of [`realtime_models`](Self::realtime_models).
    pub fn is_realtime(self, model: &str) -> bool {
        self.realtime_models().contains(&model.trim())
    }

    /// Whether the account names the service's address.
    pub fn needs_address(self) -> bool {
        self == Self::Compatible
    }

    /// Whether the account may have no key: a server of the user's own.
    pub fn key_optional(self) -> bool {
        self == Self::Compatible
    }

    /// Whether its request takes a `prompt` of words to expect.
    pub fn takes_prompt(self) -> bool {
        matches!(self, Self::OpenAI | Self::Groq | Self::Compatible)
    }

    /// Whether a request must name the language: Google's does.
    pub fn needs_language(self) -> bool {
        self == Self::Google
    }

    /// The API's base, before [`path`](Self::path); `None` for
    /// [`Compatible`](Self::Compatible), whose account names it.
    pub fn default_base(self) -> Option<&'static str> {
        match self {
            Self::OpenAI => Some("https://api.openai.com/v1"),
            Self::Groq => Some("https://api.groq.com/openai/v1"),
            Self::Deepgram => Some("https://api.deepgram.com/v1"),
            Self::ElevenLabs => Some("https://api.elevenlabs.io/v1"),
            Self::Mistral => Some("https://api.mistral.ai/v1"),
            Self::Google => Some("https://speech.googleapis.com/v1"),
            Self::Compatible => None,
        }
    }

    /// Where transcription is, under the base.
    pub fn path(self) -> &'static str {
        match self {
            Self::OpenAI | Self::Groq | Self::Mistral | Self::Compatible => "audio/transcriptions",
            Self::Deepgram => "listen",
            Self::ElevenLabs => "speech-to-text",
            Self::Google => "speech:recognize",
        }
    }
}

/// A transcription service and the key to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranscriptionAccount {
    pub provider: TranscriptionProvider,
    pub model: String,
    #[serde(default)]
    pub key: ApiKey,
    /// The API's base, such as `http://localhost:8000/v1`: required for
    /// [`TranscriptionProvider::Compatible`], and for the others a proxy or
    /// regional address in place of theirs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// A language code (such as `"fr"` or `"en-US"`); `None` lets the
    /// service find the language itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

impl TranscriptionAccount {
    /// An account of `provider` with its default model and no address.
    pub fn new(provider: TranscriptionProvider, key: impl Into<ApiKey>) -> Self {
        Self {
            provider,
            model: provider.default_model().to_owned(),
            key: key.into(),
            address: None,
            language: None,
        }
    }

    pub fn with_address(mut self, address: impl Into<String>) -> Self {
        self.address = Some(address.into());
        self
    }

    pub fn with_language(mut self, language: impl Into<String>) -> Self {
        self.language = Some(language.into());
        self
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into();
        self
    }

    /// Whether a request can be made with it: a key unless the service may
    /// need none, a model a request can name, a language tag when set, and
    /// an address a key may go to when one is set or needed.
    pub fn valid(&self) -> bool {
        let key = if self.provider.key_optional() {
            self.key.valid_or_empty()
        } else {
            self.key.valid()
        };
        key && valid_model(&self.model)
            && self
                .language
                .as_deref()
                .map(str::trim)
                .is_none_or(|code| code.is_empty() || valid_language(code))
            && match &self.address {
                Some(_) => self.base().is_some(),
                None => !self.provider.needs_address(),
            }
    }

    /// The API's base: the account's address (HTTPS, or plain HTTP on this
    /// machine or its network), else the service's own.
    pub fn base(&self) -> Option<url::Url> {
        match self.address.as_deref().map(str::trim) {
            Some(address) if !address.is_empty() => service_base(address, LocalHttp::Network),
            _ => self
                .provider
                .default_base()
                .and_then(|base| url::Url::parse(base).ok()),
        }
    }

    /// The language set, trimmed, if any.
    pub fn language(&self) -> Option<&str> {
        self.language
            .as_deref()
            .map(str::trim)
            .filter(|code| !code.is_empty())
    }
}
