//! Gemini's speech, streamed: server-sent events whose JSON carries base64
//! pieces of 16-bit mono PCM. [`Events`] turns each `data:` line into the
//! bytes of one WAV stream, header first, with no reader of its own: the app
//! hands it lines as they arrive.

use {
    crate::{Error, wav},
    base64::{Engine, engine::general_purpose::STANDARD},
    serde::Deserialize,
    serde_json::{Value, json},
};

/// The prebuilt voices and the style Google gives each.
pub const VOICES: &[(&str, &str)] = &[
    ("Kore", "Firm"),
    ("Puck", "Upbeat"),
    ("Charon", "Informative"),
    ("Zephyr", "Bright"),
    ("Fenrir", "Excitable"),
    ("Leda", "Youthful"),
    ("Orus", "Firm"),
    ("Aoede", "Breezy"),
    ("Callirrhoe", "Easy-going"),
    ("Autonoe", "Bright"),
    ("Enceladus", "Breathy"),
    ("Iapetus", "Clear"),
    ("Umbriel", "Easy-going"),
    ("Algieba", "Smooth"),
    ("Despina", "Smooth"),
    ("Erinome", "Clear"),
    ("Algenib", "Gravelly"),
    ("Rasalgethi", "Informative"),
    ("Laomedeia", "Upbeat"),
    ("Achernar", "Soft"),
    ("Alnilam", "Firm"),
    ("Schedar", "Even"),
    ("Gacrux", "Mature"),
    ("Pulcherrima", "Forward"),
    ("Achird", "Friendly"),
    ("Zubenelgenubi", "Casual"),
    ("Vindemiatrix", "Gentle"),
    ("Sadachbia", "Lively"),
    ("Sadaltager", "Knowledgeable"),
    ("Sulafat", "Warm"),
];

/// The most an answer should be read to: base64 makes it a third larger
/// than its audio, about 12 minutes of it.
pub const LIMIT: u64 = 48 * 1024 * 1024;

/// The rate of samples whose MIME type names none.
pub const RATE: u32 = 24_000;

/// Flash-Lite, Google's quickest speech model, streamed.
pub(crate) fn request(voice: &str, text: &str) -> (String, Value) {
    (
        "https://generativelanguage.googleapis.com/v1beta/models/\
         gemini-3.8-flash-lite-tts:streamGenerateContent?alt=sse"
            .into(),
        json!({
            "contents": [{ "role": "user", "parts": [{ "text": text }] }],
            "generationConfig": {
                "responseModalities": ["AUDIO"],
                "speechConfig": { "voiceConfig": { "prebuiltVoiceConfig": { "voiceName": voice } } },
            },
        }),
    )
}

/// Turns Gemini's events into one WAV stream.
#[derive(Debug, Default)]
pub struct Events {
    started: bool,
}

impl Events {
    /// The audio bytes in one line of the event stream, the WAV header
    /// before the first: empty for a line without audio (a comment, a
    /// keep-alive, a blocked prompt).
    pub fn line(&mut self, line: &str) -> Result<Vec<u8>, Error> {
        match line.trim_end().strip_prefix("data:") {
            Some(data) => self.event(data.trim_start()),
            None => Ok(Vec::new()),
        }
    }

    /// Whether any audio came.
    pub fn started(&self) -> bool {
        self.started
    }

    fn event(&mut self, event: &str) -> Result<Vec<u8>, Error> {
        #[derive(Deserialize)]
        struct Event {
            #[serde(default)]
            candidates: Vec<Candidate>,
            error: Option<Problem>,
        }
        #[derive(Deserialize)]
        struct Problem {
            message: String,
        }
        #[derive(Deserialize)]
        struct Candidate {
            content: Option<Content>,
        }
        #[derive(Deserialize)]
        struct Content {
            #[serde(default)]
            parts: Vec<Part>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Part {
            inline_data: Option<Blob>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Blob {
            #[serde(default)]
            mime_type: String,
            data: String,
        }
        let event: Event = serde_json::from_str(event)?;
        if let Some(problem) = event.error {
            return Err(Error::Stream(problem.message));
        }
        let mut out = Vec::new();
        let blobs = event
            .candidates
            .into_iter()
            .filter_map(|candidate| candidate.content)
            .flat_map(|content| content.parts)
            .filter_map(|part| part.inline_data);
        for blob in blobs {
            let audio = STANDARD.decode(blob.data.as_bytes())?;
            if audio.is_empty() {
                continue;
            }
            if !self.started {
                self.started = true;
                if !wav::is_wav(&audio) {
                    out.extend(wav::header(rate(&blob.mime_type), 1));
                }
            }
            out.extend(audio);
        }
        Ok(out)
    }
}

/// The rate in a MIME type such as `audio/L16;codec=pcm;rate=24000`.
pub fn rate(mime: &str) -> u32 {
    mime.split(';')
        .filter_map(|part| part.trim().strip_prefix("rate="))
        .find_map(|rate| rate.parse().ok())
        .filter(|rate| (8_000..=192_000).contains(rate))
        .unwrap_or(RATE)
}
