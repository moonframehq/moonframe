//! A speech-to-text service: any of `moonframe_voice_core`'s (OpenAI, Groq,
//! Deepgram, ElevenLabs, Mistral, Google), or a server of the user's own
//! with OpenAI's `audio/transcriptions` request. The key stays here, read
//! from an environment variable named in the settings, never from a mod.
//!
//! Settings: `provider` (the service's name; without it, an OpenAI-style
//! server at `url`), `url` (that server's API base, or a proxy in place of a
//! service's own: https, or http on this machine), `model` (the service's
//! default without it, except a server of the user's own), `key_env`,
//! `language` (a code such as "fr") and `prompt` (words to expect, for the
//! services that take them).

use {
    super::Cancel,
    crate::cloud::{self, CloudError},
    moonframe_voice_core::{
        ApiKey, LocalHttp, loopback_host, service_base,
        stt::{TranscriptionAccount, TranscriptionOptions, TranscriptionProvider},
        valid_language, valid_model,
    },
    serde_json::Value,
    std::path::Path,
};

#[derive(Clone, Debug)]
pub(super) struct Remote {
    /// Without its key, which is read for each take.
    account: TranscriptionAccount,
    key_env: Option<String>,
    prompt: Option<String>,
}

impl Remote {
    pub(super) fn read(value: &Value) -> Result<Self, String> {
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let provider = match text("provider") {
            Some(name) => TranscriptionProvider::from_id(&name)
                .ok_or_else(|| format!("unknown provider `{name}`"))?,
            None => TranscriptionProvider::Compatible,
        };
        let url = text("url");
        if let Some(url) = &url
            && service_base(url, LocalHttp::Loopback).is_none()
        {
            return Err("`url` must be https, or http on this machine".into());
        }
        if url.is_none() && provider.needs_address() {
            return Err("needs a `url`".into());
        }
        let model = match text("model") {
            Some(model) => model,
            None if provider == TranscriptionProvider::Compatible => {
                return Err("needs a `model`".into());
            },
            None => provider.default_model().to_owned(),
        };
        if !valid_model(&model) {
            return Err("`model` must be a model's name".into());
        }
        if provider.is_realtime(&model) {
            return Err(format!(
                "`{model}` streams in real time; name a model that takes a recording"
            ));
        }
        let language = text("language");
        if language
            .as_deref()
            .is_some_and(|code| !valid_language(code))
        {
            return Err("`language` must be a code such as \"fr\"".into());
        }
        let key_env = text("key_env");
        if key_env.as_deref().is_some_and(|name| !variable(name)) {
            return Err("`key_env` must be a variable's name".into());
        }
        if key_env.is_none() && !provider.key_optional() {
            return Err(format!(
                "needs a `key_env`: {} takes a key",
                provider.name()
            ));
        }
        Ok(Self {
            account: TranscriptionAccount {
                provider,
                model,
                key: ApiKey::default(),
                address: url,
                language,
            },
            key_env,
            prompt: text("prompt"),
        })
    }

    /// A server of the user's own on this machine keeps the voice here. A
    /// service's address here is a proxy, which passes it on.
    pub(super) fn on_this_computer(&self) -> bool {
        (self.account.address.as_deref())
            .filter(|_| self.account.provider == TranscriptionProvider::Compatible)
            .and_then(|address| service_base(address, LocalHttp::Loopback))
            .is_some_and(|base| base.host_str().is_some_and(loopback_host))
    }

    pub(super) fn check(&self) -> Option<String> {
        let name = self.key_env.as_deref()?;
        key(name)
            .is_none()
            .then(|| format!("Set {name} to use this engine"))
    }

    pub(super) fn transcribe(&self, file: &Path, cancel: &Cancel) -> Result<String, String> {
        if cancel.is_set() {
            return Err("Cancelled".into());
        }
        let audio =
            std::fs::read(file).map_err(|error| format!("Could not read the take: {error}"))?;
        let mut account = self.account.clone();
        if let Some(name) = &self.key_env {
            account.key =
                ApiKey::new(key(name).ok_or_else(|| format!("Set {name} to use this engine"))?);
        }
        let options = TranscriptionOptions {
            language: None,
            prompt: self.prompt.as_deref(),
        };
        cloud::transcribe(&account, &audio, &options, cancel).map_err(|error| match error {
            CloudError::Voice(
                moonframe_voice_core::Error::NoText | moonframe_voice_core::Error::Json(_),
            ) => "The speech service sent no text".to_owned(),
            CloudError::Voice(moonframe_voice_core::Error::InvalidAccount) => {
                "The key in the environment can't be sent: check it".to_owned()
            },
            other => other.to_string(),
        })
    }
}

pub(crate) fn variable(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|letter| letter.is_ascii_alphanumeric() || letter == '_')
}

/// The variable's value. An app opened from the Dock doesn't have what the
/// user's shell profile exports, so the login shell is asked after this
/// process. `name` was checked by [`variable`], and goes as an argument.
pub(crate) fn key(name: &str) -> Option<String> {
    let found = std::env::var(name).ok().or_else(|| login_shell(name))?;
    let found = found.trim().to_owned();
    (!found.is_empty()).then_some(found)
}

#[cfg(unix)]
fn login_shell(name: &str) -> Option<String> {
    let shell = std::env::var_os("SHELL")?;
    let output = std::process::Command::new(shell)
        .args(["-l", "-c", "printenv \"$0\"", name])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8(output.stdout).ok()?;
    // A profile may print before the command, so only the last line counts.
    output
        .status
        .success()
        .then(|| text.lines().last().map(str::to_owned))
        .flatten()
}

#[cfg(not(unix))]
fn login_shell(_: &str) -> Option<String> {
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, serde_json::json};

    #[test]
    fn a_proxy_on_this_computer_still_sends_the_voice_on() {
        let here = |value: Value| Remote::read(&value).unwrap().on_this_computer();
        assert!(here(
            json!({ "url": "http://localhost:8000/v1", "model": "whisper" })
        ));
        assert!(!here(
            json!({ "url": "https://example.com/v1", "model": "whisper" })
        ));
        let proxy = json!({
            "provider": "openai", "url": "http://localhost:4000", "key_env": "OPENAI_API_KEY",
        });
        assert!(!here(proxy));
    }
}
