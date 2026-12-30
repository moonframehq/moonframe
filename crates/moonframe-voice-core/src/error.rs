//! What can go wrong building a request or reading an answer.

/// Why a request could not be built, or an answer read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The account lacks a usable key, model, voice, language or address.
    #[error("Check the provider's API key, model, voice and address")]
    InvalidAccount,
    /// Nothing to say, or more than one request carries.
    #[error("Speech requests take 1 to {max} bytes of text")]
    TextLength { max: usize },
    /// The audio is not 16-bit mono PCM WAV where the provider needs one.
    #[error("The audio is not 16-bit mono PCM WAV: {0}")]
    Wav(&'static str),
    /// The provider said no: its status and, when it gave any, its words.
    #[error("The provider returned HTTP {status}: {detail}")]
    Refused { status: u16, detail: String },
    /// The answer was not the JSON expected.
    #[error("The provider sent an answer that cannot be read: {0}")]
    Json(#[from] serde_json::Error),
    /// The answer was JSON, but held no text.
    #[error("The provider sent no text")]
    NoText,
    /// A streamed answer carried a problem instead of audio.
    #[error("The provider stopped: {0}")]
    Stream(String),
    /// Base64 in an answer that did not decode.
    #[error("The provider sent audio that cannot be decoded")]
    Base64(#[from] base64::DecodeError),
}

impl From<moonkit_voice::Error> for Error {
    fn from(error: moonkit_voice::Error) -> Self {
        use moonkit_voice::Error as AudioError;
        Self::Wav(match error {
            AudioError::MissingHeader => "no RIFF/WAVE header",
            AudioError::ShortFormat => "short fmt chunk",
            AudioError::DataBeforeFormat => "data before fmt",
            AudioError::MissingData => "no data chunk",
            AudioError::UnsupportedRate(_) => "unsupported sample rate",
            _ => "not 16-bit mono PCM",
        })
    }
}
