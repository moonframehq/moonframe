//! A Coqui TTS server (`tts-server`), on the user's own computer or network:
//! no key and no model to name, as it runs the one it was started with. It
//! says its voices and their language as MaryTTS does, a line each.

use crate::{
    Error, HttpRequest,
    address::join,
    discover::MAX_VOICES,
    tts::{MAX_TEXT, VoiceChoice},
};

/// The request listing the voices of the server at `base`.
pub fn voices_request(base: &url::Url) -> HttpRequest {
    HttpRequest::get(join(base, "voices").as_str())
}

/// The voices in an answer to [`voices_request`]: `name locale gender` lines,
/// where only the name may have spaces, or end in a line break: VCTK's first
/// speaker is `"ED\n"`, and is asked for by that. None if it is no such
/// answer, which tells a Coqui server from another.
pub fn parse_voices(body: &[u8]) -> Option<Vec<VoiceChoice>> {
    let text = std::str::from_utf8(body).ok()?;
    let mut voices = Vec::new();
    // A name whose line ended before its locale.
    let mut broken: Option<&str> = None;
    for line in text.lines().map(str::trim_end) {
        if voices.len() == MAX_VOICES {
            return Some(voices);
        }
        if line.is_empty() {
            continue;
        }
        let (name, id) = match (voice_in(line), broken.take()) {
            (Some(""), Some(name)) => (name, format!("{name}\n")),
            (Some(name), None) if !name.is_empty() => (name, name.to_owned()),
            (None, None) => {
                broken = Some(line);
                continue;
            },
            _ => return None,
        };
        voices.push(VoiceChoice::new(id, name));
    }
    (broken.is_none() && !voices.is_empty()).then_some(voices)
}

/// The name in a `name locale gender` line, if it is one.
fn voice_in(line: &str) -> Option<&str> {
    let (rest, gender) = line.rsplit_once(' ')?;
    let (name, locale) = rest.rsplit_once(' ')?;
    let known = matches!(gender, "u" | "male" | "female" | "m" | "f")
        && !locale.is_empty()
        && locale.len() <= 12
        && !locale.contains(['<', '{', '"']);
    known.then(|| name.trim())
}

/// The request reading `text`, answered by a WAV file. A server with one voice
/// or one language does without what it has no choice of.
pub fn request(
    base: &url::Url,
    text: &str,
    voice: &str,
    language: &str,
) -> Result<HttpRequest, Error> {
    if text.trim().is_empty() {
        return Err(Error::TextLength { max: MAX_TEXT });
    }
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    form.append_pair("text", text);
    if !voice.is_empty() {
        form.append_pair("speaker_id", voice);
    }
    if !language.is_empty() {
        form.append_pair("language_id", language);
    }
    // Posted, so no address in a log holds the words.
    let request = HttpRequest::post(join(base, "api/tts").as_str(), form.finish().into_bytes());
    Ok(request.header("Content-Type", "application/x-www-form-urlencoded"))
}
