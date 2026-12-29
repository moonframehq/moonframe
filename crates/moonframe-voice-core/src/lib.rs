//! Voice without I/O: the speech-to-text ([`stt`]) and text-to-speech
//! ([`tts`]) services an app may use, the accounts naming them, and for each
//! the HTTP request to send and how to read its answer.
//!
//! Nothing here opens a socket, a file or a device. A request comes back as
//! an [`HttpRequest`] (method, address, headers and body) that the app sends
//! with its own client, ureq in Moonframe and Sheprd, reqwest in Moltis, and
//! the answer's bytes come back here to be read. So one crate holds what each
//! service wants, and every app keeps its own threads, runtime and timeouts.
//!
//! Besides the services: [`Wav`] for 16-bit mono PCM, [`speakable`] for text
//! a voice should read (Markdown, code, tables and links left out), and
//! [`SpeechChunks`] to cut an answer still arriving into pieces to speak.

// keep-sorted start
mod address;
mod chunks;
pub mod discover;
mod error;
mod http;
mod key;
pub mod stt;
pub mod tts;
// keep-sorted end

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

/// The `url` crate this one's addresses are made with.
pub use url;
pub use {
    address::{LocalHttp, local_host, loopback_host, service_base},
    chunks::SpeechChunks,
    error::Error,
    http::{HttpRequest, Method, Multipart, boundary, error_detail, refusal, refusal_message},
    key::ApiKey,
    moonkit_voice::{
        GATHER, LINK_WORDS, LONGEST, Wav, remove_code_fences, remove_tables, speakable,
        speakable_with, wav,
    },
};

/// Whether `name` is a model a request can name: printable ASCII, without
/// what would end a query parameter.
pub fn valid_model(name: &str) -> bool {
    (1..=128).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !matches!(byte, b'&' | b'?' | b'#'))
}

/// Whether `code` is a language tag a request can carry, such as `"fr"`,
/// `"en"` or `"en-US"`.
pub fn valid_language(code: &str) -> bool {
    (2..=35).contains(&code.len())
        && code
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}
