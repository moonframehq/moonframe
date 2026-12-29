//! Text to speech: the services that read text aloud, the account naming one
//! and its voice, and the request for each piece of text ([`request`]).

pub mod coqui;
pub mod gemini;
pub mod google;
mod request;

pub use request::{
    MAX_TEXT, SpeechAnswer, SpeechRequest, elevenlabs_voices, elevenlabs_voices_request, request,
};

use {
    crate::{ApiKey, LocalHttp, service_base, valid_model},
    serde::{Deserialize, Serialize},
};

/// A service that turns text into speech.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpeechProvider {
    ElevenLabs,
    OpenAI,
    /// Google's Gemini API, with a key from Google AI Studio.
    Gemini,
    Deepgram,
    OpenRouter,
    /// Any service with OpenAI's speech API at its own address, such as a
    /// model server running on the user's machine.
    Custom,
}

/// A voice to pick: the id a request names, and what to show for it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceChoice {
    pub voice_id: String,
    pub name: String,
}

impl VoiceChoice {
    pub fn new(voice_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            voice_id: voice_id.into(),
            name: name.into(),
        }
    }
}

impl SpeechProvider {
    /// Every one, in the order a picker lists them.
    pub const ALL: &'static [Self] = &[
        Self::ElevenLabs,
        Self::OpenAI,
        Self::Gemini,
        Self::Deepgram,
        Self::OpenRouter,
        Self::Custom,
    ];
    /// The model an account of [`Custom`](Self::Custom) naming none asks
    /// for: every OpenAI-compatible server accepts it.
    pub const CUSTOM_MODEL: &'static str = "tts-1";

    pub fn name(self) -> &'static str {
        match self {
            Self::ElevenLabs => "ElevenLabs",
            Self::OpenAI => "OpenAI",
            Self::Gemini => "Gemini",
            Self::Deepgram => "Deepgram",
            Self::OpenRouter => "OpenRouter",
            Self::Custom => "Custom",
        }
    }

    /// Its name in settings and JSON, as serde writes it.
    pub fn id(self) -> &'static str {
        match self {
            Self::ElevenLabs => "elevenlabs",
            Self::OpenAI => "openai",
            Self::Gemini => "gemini",
            Self::Deepgram => "deepgram",
            Self::OpenRouter => "openrouter",
            Self::Custom => "custom",
        }
    }

    /// The one with the settings name `id`, ignoring case.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|provider| provider.id().eq_ignore_ascii_case(id.trim()))
    }

    pub fn default_voice(self) -> &'static str {
        match self {
            Self::ElevenLabs => "JBFqnCBsd6RMkjVDRZzb",
            Self::OpenAI => "marin",
            Self::Gemini => "Kore",
            Self::Deepgram => "aura-2-thalia-en",
            Self::OpenRouter => "en_paul_neutral",
            Self::Custom => "alloy",
        }
    }

    /// The voices known without asking the service, the default first. A
    /// server of the user's own defines its own, so it lists none here:
    /// [`crate::discover`] asks it. ElevenLabs lists the account's own
    /// voices ([`elevenlabs_voices_request`]).
    pub fn voice_choices(self) -> Vec<VoiceChoice> {
        let ids: &[&str] = match self {
            Self::Gemini => {
                return gemini::VOICES
                    .iter()
                    .map(|(id, style)| VoiceChoice::new(*id, format!("{id} · {style}")))
                    .collect();
            },
            Self::OpenAI => &["marin", "cedar", "coral", "alloy", "nova", "sage"],
            Self::Deepgram => &["aura-2-thalia-en", "aura-2-apollo-en"],
            Self::Custom => &[],
            Self::ElevenLabs | Self::OpenRouter => &[self.default_voice()],
        };
        ids.iter().map(|id| VoiceChoice::new(*id, *id)).collect()
    }

    /// Whether the account names the service's address.
    pub fn needs_address(self) -> bool {
        self == Self::Custom
    }

    /// Whether the account may have no key: a server of the user's own.
    pub fn key_optional(self) -> bool {
        self == Self::Custom
    }
}

/// A speech service, the key to it and the voice to read with.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechAccount {
    pub provider: SpeechProvider,
    pub voice: String,
    #[serde(default)]
    pub key: ApiKey,
    /// The API's base, such as `http://localhost:8000/v1`, for
    /// [`SpeechProvider::Custom`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<String>,
    /// The model to ask for, for [`SpeechProvider::Custom`]; empty means
    /// [`SpeechProvider::CUSTOM_MODEL`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl SpeechAccount {
    /// An account of `provider` with its default voice.
    pub fn new(provider: SpeechProvider, key: impl Into<ApiKey>) -> Self {
        Self {
            provider,
            voice: provider.default_voice().to_owned(),
            key: key.into(),
            address: None,
            model: None,
        }
    }

    pub fn with_voice(mut self, voice: impl Into<String>) -> Self {
        self.voice = voice.into();
        self
    }

    pub fn with_address(mut self, address: impl Into<String>) -> Self {
        self.address = Some(address.into());
        self
    }

    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = Some(model.into());
        self
    }

    pub fn valid(&self) -> bool {
        let key = if self.provider.key_optional() {
            self.key.valid_or_empty()
        } else {
            self.key.valid()
        };
        key && (1..=96).contains(&self.voice.len())
            && self.voice_is_nameable()
            && (!self.provider.needs_address()
                || (self.base().is_some()
                    && self
                        .model
                        .as_deref()
                        .is_none_or(|model| model.is_empty() || valid_model(model))))
    }

    /// Whether a request can name the voice. The fixed services put it in a
    /// URL path or query, where only path-safe characters survive; a server
    /// of the user's own reads it from the JSON body, so there it only has
    /// to stay printable.
    fn voice_is_nameable(&self) -> bool {
        if self.provider == SpeechProvider::Custom {
            self.voice
                .bytes()
                .all(|byte| byte.is_ascii_graphic() || byte == b' ' || byte >= 0x80)
        } else {
            self.voice
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        }
    }

    /// The service's API base, for a provider naming an address.
    pub fn base(&self) -> Option<url::Url> {
        self.address
            .as_deref()
            .and_then(|address| service_base(address, LocalHttp::Network))
    }

    /// The model a request to a custom service names: the account's, or
    /// [`SpeechProvider::CUSTOM_MODEL`].
    pub fn model(&self) -> &str {
        self.model
            .as_deref()
            .map(str::trim)
            .filter(|model| !model.is_empty())
            .unwrap_or(SpeechProvider::CUSTOM_MODEL)
    }
}
