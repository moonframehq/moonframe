//! Voices asked for in a request of their own: Google Cloud's and a Coqui
//! server's, whose language is a part of it.

use {
    super::{Manner, Sink, Speak, play_wav},
    crate::{
        Cancel,
        cloud::{MAX_SPEECH, fetch},
        engine::key,
    },
    moonframe_voice_core::{
        ApiKey,
        tts::{coqui, google},
        url::Url,
    },
    std::time::Duration,
};

/// A model on the user's own computer may be slow.
const TIMEOUT: Duration = Duration::from_secs(60);

pub(super) struct Google {
    pub(super) key_env: String,
}

impl Speak for Google {
    fn check(&self) -> Option<String> {
        let missing = key(&self.key_env).is_none();
        missing.then(|| format!("Set {} to use this voice", self.key_env))
    }

    fn say(
        &self,
        text: &str,
        manner: &Manner,
        cancel: &Cancel,
        sink: Sink<'_>,
    ) -> Result<(), String> {
        let name = &self.key_env;
        let key = key(name).ok_or_else(|| format!("Set {name} to use this voice"))?;
        let request = google::request(
            &ApiKey::new(key),
            text,
            &manner.voice,
            &manner.language,
            manner.speed,
        )
        .map_err(|error| error.to_string())?;
        // Its sound comes in JSON, a third larger.
        let body = fetch(&request, cancel, MAX_SPEECH * 2, TIMEOUT);
        let body = body.map_err(|error| error.to_string())?;
        play_wav(
            &google::sound(&body).map_err(|error| error.to_string())?,
            sink,
        )
    }
}

pub(in super::super) struct Coqui(pub(in super::super) Url);

impl Speak for Coqui {
    fn check(&self) -> Option<String> {
        None
    }

    fn say(
        &self,
        text: &str,
        manner: &Manner,
        cancel: &Cancel,
        sink: Sink<'_>,
    ) -> Result<(), String> {
        // As its model for many languages names Chinese.
        let language = match manner.language.as_str() {
            "zh" => "zh-cn",
            other => other,
        };
        let request = coqui::request(&self.0, text, &manner.voice, language)
            .map_err(|error| error.to_string())?;
        let body = fetch(&request, cancel, MAX_SPEECH, TIMEOUT);
        play_wav(&body.map_err(|error| error.to_string())?, sink)
    }
}
