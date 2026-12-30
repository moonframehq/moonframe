//! The voices that read an answer aloud, as `[settings.voices]` names them:
//! the ones on this computer (`local`), the system's own (`system`), a
//! program of the user's (`command`: Piper, a script) or a service
//! (`remote`: ElevenLabs, OpenAI, Gemini, Google Cloud, Deepgram, OpenRouter,
//! or a server with OpenAI's speech request). The servers the user adds bring
//! theirs too (see [`super::servers`]). Each gives samples as they are ready.

use {
    crate::{
        Cancel, cloud,
        engine::{check_program, expand, key, resolve, variable},
        local::{self, Models, Store},
        run,
    },
    moonframe_providers::to_json,
    moonframe_voice_core::{
        ApiKey, LocalHttp, Wav, service_base,
        tts::{SpeechAccount, SpeechAnswer, SpeechProvider, google},
    },
    serde_json::{Value, json},
    std::{io::Write as _, path::PathBuf, sync::Arc, time::Duration},
    symphonia::core::{
        audio::SampleBuffer, codecs::DecoderOptions, errors::Error as Mp3Error,
        formats::FormatOptions, io::MediaSourceStream, meta::MetadataOptions, probe::Hint,
    },
};

mod servers;

pub(super) use servers::Coqui;

/// How long a program may take over one piece of an answer.
const TIMEOUT: Duration = Duration::from_secs(60);
/// Words a minute at speed 1, for programs told a rate.
const RATE: f32 = 175.0;
/// Quiet between two sentences, in seconds.
const GAP: f32 = 0.25;

/// How to read: which of the engine's voices, its language and pace.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Manner {
    pub(super) voice: String,
    pub(super) language: String,
    pub(super) speed: f32,
}

/// Mono samples at a rate, as they are ready.
pub(super) type Sink<'a> = &'a mut dyn FnMut(&[f32], u32);

pub(super) trait Speak: Send + Sync {
    /// Why it can't speak now, as the user reads it. May take a moment.
    fn check(&self) -> Option<String>;
    /// The files of the model it runs here, if it does.
    fn files(&self) -> Option<Arc<Models>> {
        None
    }
    /// Reads `text` into `sink`, ending early once `cancel` is set.
    fn say(
        &self,
        text: &str,
        manner: &Manner,
        cancel: &Cancel,
        sink: Sink<'_>,
    ) -> Result<(), String>;
}

#[derive(Clone)]
pub(super) struct Voice {
    pub(super) name: String,
    pub(super) title: String,
    pub(super) kind: &'static str,
    /// Whether what is read leaves this computer.
    pub(super) remote: bool,
    /// The voices to pick from, `(id, name)`, the default first.
    pub(super) choices: Vec<(String, String)>,
    pub(super) speaker: Arc<dyn Speak>,
}

impl Voice {
    fn read(name: &str, value: &Value, store: &Arc<Store>) -> Result<Self, String> {
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
        };
        let mut choices = Vec::new();
        let mut remote = false;
        let (kind, speaker): (_, Arc<dyn Speak>) = match text("kind") {
            Some("local") => {
                choices = speech_engine::VOICES
                    .iter()
                    .map(|(id, name)| ((*id).to_owned(), (*name).to_owned()))
                    .collect();
                ("local", Arc::new(OnThisComputer(Arc::clone(store))))
            },
            Some("system") => ("system", Arc::new(Program::system())),
            Some("command") => {
                let program = Program::read(value)?;
                choices = program.choices();
                ("command", Arc::new(program))
            },
            Some("remote") if text("provider") == Some("google") => {
                let key_env = text("key_env").filter(|name| variable(name));
                let key_env = key_env.ok_or("needs a `key_env`: Google takes a key")?;
                remote = true;
                choices = google::voices()
                    .into_iter()
                    .map(|voice| (voice.voice_id, voice.name))
                    .collect();
                (
                    "remote",
                    Arc::new(servers::Google {
                        key_env: key_env.to_owned(),
                    }),
                )
            },
            Some("remote") => {
                let service = Service::read(value)?;
                remote = !service.on_this_computer();
                choices = service.choices();
                ("remote", Arc::new(service))
            },
            Some(other) => return Err(format!("unknown kind `{other}`")),
            None => return Err("needs a `kind`".into()),
        };
        Ok(Self {
            name: name.to_owned(),
            title: text("title").unwrap_or(name).to_owned(),
            kind,
            remote,
            choices,
            speaker,
        })
    }

    /// All that the settings name, and what could not be read.
    pub(super) fn all(
        settings: &moonframe_core::Data,
        store: &Arc<Store>,
    ) -> (Vec<Self>, Vec<String>) {
        let settings = to_json(settings);
        let mut problems = Vec::new();
        let voices = settings
            .get("voices")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
            .filter_map(|(name, value)| {
                Self::read(name, value, store)
                    .map_err(|problem| problems.push(format!("voice {name}: {problem}")))
                    .ok()
            })
            .collect();
        (voices, problems)
    }

    /// `reason` is what its check found; none before it ran.
    pub(super) fn publish(&self, checked: Option<&Option<String>>) -> Value {
        let mut value = json!({
            "name": self.name,
            "title": self.title,
            "kind": self.kind,
            "remote": self.remote,
            "ready": checked.is_some_and(Option::is_none),
            "reason": checked.cloned().flatten(),
            "voices": self.choices.iter()
                .map(|(id, name)| json!({ "id": id, "name": name }))
                .collect::<Vec<_>>(),
        });
        if let Some(files) = self.speaker.files() {
            value["model"] = local::publish(&files);
        }
        value
    }
}

struct OnThisComputer(Arc<Store>);

impl Speak for OnThisComputer {
    fn check(&self) -> Option<String> {
        (!self.0.voice_files().ready()).then(|| local::NO_VOICE.to_owned())
    }

    fn files(&self) -> Option<Arc<Models>> {
        Some(self.0.voice_files())
    }

    fn say(
        &self,
        text: &str,
        manner: &Manner,
        cancel: &Cancel,
        sink: Sink<'_>,
    ) -> Result<(), String> {
        let rate = speech_engine::SAMPLE_RATE;
        let known = |list: &[(&'static str, &'static str)], wanted: &str| {
            let found = list.iter().find(|(id, _)| *id == wanted);
            found.or(list.first()).map_or("", |(id, _)| *id)
        };
        let voice = known(speech_engine::VOICES, &manner.voice);
        let language = known(speech_engine::LANGUAGES, &manner.language);
        for sentence in sentences(text) {
            if cancel.is_set() {
                break;
            }
            let sentence = speech_engine::Sentence {
                text: &sentence,
                voice,
                speed: manner.speed,
                language,
                seed: None,
            };
            self.0
                .say(&sentence, cancel.flag(), &mut |samples| sink(samples, rate))?;
            sink(&vec![0.0; (rate as f32 * GAP) as usize], rate);
        }
        Ok(())
    }
}

/// `text` a sentence at a time, as the local voice reads it: common
/// abbreviations and initials end none.
fn sentences(text: &str) -> Vec<String> {
    const ABBREVIATIONS: &[&str] = &[
        "Mr.", "Mrs.", "Ms.", "Dr.", "Prof.", "Sr.", "Jr.", "etc.", "e.g.", "i.e.", "vs.", "Inc.",
        "Ltd.", "Co.", "St.",
    ];
    let mut out: Vec<String> = Vec::new();
    let mut open = false;
    for word in text.split_whitespace() {
        match out.last_mut().filter(|_| open) {
            Some(sentence) => {
                sentence.push(' ');
                sentence.push_str(word);
            },
            None => out.push(word.to_owned()),
        }
        let initial = word.len() == 2 && word.starts_with(|c: char| c.is_ascii_uppercase());
        open = !word.ends_with(['.', '!', '?', '…', '。', '！', '？'])
            || ABBREVIATIONS.contains(&word)
            || (initial && word.ends_with('.'));
    }
    out
}

/// A program that writes a WAV file: `{text}` in its arguments is a file
/// with the words, `{file}` the one to write, `{rate}` words a minute and
/// `{length}` how long each sound lasts, 1 being the voice's own. With a
/// `voices` folder, `{voice}` is the `.onnx` file picked there.
struct Program {
    words: Vec<String>,
    folder: Option<PathBuf>,
}

impl Program {
    fn system() -> Self {
        let words: &[&str] = if cfg!(target_os = "macos") {
            &[
                "/usr/bin/say",
                "-r",
                "{rate}",
                "-f",
                "{text}",
                "-o",
                "{file}",
                "--file-format=WAVE",
                "--data-format=LEI16@22050",
            ]
        } else {
            &["espeak-ng", "-s", "{rate}", "-f", "{text}", "-w", "{file}"]
        };
        Self {
            words: words.iter().map(|word| (*word).to_owned()).collect(),
            folder: None,
        }
    }

    fn read(value: &Value) -> Result<Self, String> {
        let words: Vec<String> = value
            .get("command")
            .and_then(Value::as_array)
            .ok_or("needs a `command` list")?
            .iter()
            .filter_map(|word| word.as_str().map(expand))
            .collect();
        for needed in ["{text}", "{file}"] {
            if !words.iter().skip(1).any(|word| word.contains(needed)) {
                return Err(format!("`command` must have `{needed}`"));
            }
        }
        let folder = value.get("voices").and_then(Value::as_str).map(expand);
        Ok(Self {
            words,
            folder: folder.map(PathBuf::from),
        })
    }

    fn name(&self) -> &str {
        self.words.first().map_or("", String::as_str)
    }

    /// The voices in its folder that have both their files, by their names.
    fn choices(&self) -> Vec<(String, String)> {
        let Some(folder) = &self.folder else {
            return Vec::new();
        };
        let mut names: Vec<String> = (std::fs::read_dir(folder).into_iter().flatten().flatten())
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let voice = name.strip_suffix(".onnx")?;
                // One still downloading, or without what describes it.
                folder
                    .join(format!("{name}.json"))
                    .is_file()
                    .then(|| voice.to_owned())
            })
            .collect();
        names.sort();
        names.into_iter().map(|name| (name.clone(), name)).collect()
    }
}

impl Speak for Program {
    fn check(&self) -> Option<String> {
        if resolve(self.name()).is_none() {
            return Some(format!("Install `{}` to use this voice", self.name()));
        }
        if let Some(folder) = &self.folder {
            let none = self.choices().is_empty();
            return none.then(|| {
                format!(
                    "Put a voice, its .onnx and .onnx.json files, in {}",
                    folder.display()
                )
            });
        }
        check_program(self.name(), &self.words)
    }

    fn say(
        &self,
        text: &str,
        manner: &Manner,
        cancel: &Cancel,
        sink: Sink<'_>,
    ) -> Result<(), String> {
        let failed = |error: std::io::Error| format!("Could not keep the speech: {error}");
        let program =
            resolve(self.name()).ok_or_else(|| format!("`{}` isn't installed", self.name()))?;
        // Files of this user's alone, so no argument shows what is said.
        let folder = tempfile::Builder::new()
            .prefix("moonframe-voice-")
            .tempdir()
            .map_err(failed)?;
        let (words, spoken) = (folder.path().join("text"), folder.path().join("speech.wav"));
        std::fs::File::create(&words)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .map_err(failed)?;
        let rate = format!("{:.0}", RATE * manner.speed);
        let length = format!("{:.2}", 1.0 / manner.speed);
        let voice = (self.folder.as_ref())
            .map(|folder| folder.join(format!("{}.onnx", manner.voice)))
            .unwrap_or_default();
        let arguments = self.words.iter().skip(1).map(|word| {
            word.replace("{text}", &words.to_string_lossy())
                .replace("{file}", &spoken.to_string_lossy())
                .replace("{rate}", &rate)
                .replace("{length}", &length)
                .replace("{voice}", &voice.to_string_lossy())
        });
        run::run(self.name(), &program, arguments, cancel, TIMEOUT, &|_| {})?.ok(self.name())?;
        play_wav(&std::fs::read(&spoken).map_err(failed)?, sink)
    }
}

/// A service's account, its key read from the environment for each piece.
pub(super) struct Service {
    pub(super) account: SpeechAccount,
    pub(super) key_env: Option<String>,
}

impl Service {
    fn read(value: &Value) -> Result<Self, String> {
        let text = |key: &str| {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(str::to_owned)
        };
        let provider = match text("provider") {
            Some(name) => SpeechProvider::from_id(&name)
                .ok_or_else(|| format!("unknown provider `{name}`"))?,
            None => SpeechProvider::Custom,
        };
        let url = text("url");
        if provider.needs_address()
            && !url
                .as_deref()
                .is_some_and(|url| service_base(url, LocalHttp::Loopback).is_some())
        {
            return Err("needs a `url`: https, or http on this machine".into());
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
        let mut account = SpeechAccount::new(provider, ApiKey::default());
        if let Some(voice) = text("voice") {
            account.voice = voice;
        }
        account.address = url.filter(|_| provider.needs_address());
        account.model = text("model");
        Ok(Self { account, key_env })
    }

    fn on_this_computer(&self) -> bool {
        self.account.address.as_deref().is_some_and(|url| {
            service_base(url, LocalHttp::Loopback).is_some_and(|base| base.scheme() == "http")
        })
    }

    fn choices(&self) -> Vec<(String, String)> {
        let mine = self.account.voice.clone();
        let mut choices: Vec<_> = self
            .account
            .provider
            .voice_choices()
            .into_iter()
            .map(|choice| (choice.voice_id, choice.name))
            .collect();
        match choices.iter().position(|(id, _)| *id == mine) {
            Some(at) => choices.swap(0, at),
            None => choices.insert(0, (mine.clone(), mine)),
        }
        choices
    }
}

impl Speak for Service {
    fn check(&self) -> Option<String> {
        let name = self.key_env.as_deref()?;
        key(name)
            .is_none()
            .then(|| format!("Set {name} to use this voice"))
    }

    fn say(
        &self,
        text: &str,
        manner: &Manner,
        cancel: &Cancel,
        sink: Sink<'_>,
    ) -> Result<(), String> {
        let mut account = self.account.clone();
        if let Some(name) = &self.key_env {
            let found = key(name).ok_or_else(|| format!("Set {name} to use this voice"))?;
            account.key = ApiKey::new(found);
        }
        if !manner.voice.is_empty() {
            account.voice.clone_from(&manner.voice);
        }
        let (answer, bytes) =
            cloud::speak(&account, text, cancel).map_err(|error| error.to_string())?;
        match answer {
            SpeechAnswer::Pcm(rate) => {
                let (pairs, _) = bytes.as_chunks::<2>();
                let samples: Vec<f32> = pairs
                    .iter()
                    .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32768.0)
                    .collect();
                sink(&samples, rate);
                Ok(())
            },
            SpeechAnswer::Wav | SpeechAnswer::Events => play_wav(&bytes, sink),
            SpeechAnswer::Mp3 => play_mp3(bytes, sink),
        }
    }
}

fn play_wav(bytes: &[u8], sink: Sink<'_>) -> Result<(), String> {
    let wav = Wav::parse(bytes).map_err(|error| error.to_string())?;
    let samples: Vec<f32> = wav
        .samples
        .iter()
        .map(|sample| f32::from(*sample) / 32768.0)
        .collect();
    sink(&samples, wav.rate);
    Ok(())
}

fn play_mp3(bytes: Vec<u8>, sink: Sink<'_>) -> Result<(), String> {
    let failed = |error: Mp3Error| format!("Could not read the speech service's sound: {error}");
    let source = MediaSourceStream::new(Box::new(std::io::Cursor::new(bytes)), Default::default());
    let mut format = symphonia::default::get_probe()
        .format(
            Hint::new().with_extension("mp3"),
            source,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(failed)?
        .format;
    let track = format
        .default_track()
        .ok_or("The speech service sent no sound")?;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(failed)?;
    // The end of the sound reads as an error, as does one cut short: what
    // came before either is played.
    while let Ok(packet) = format.next_packet() {
        let decoded = match decoder.decode(&packet) {
            Ok(decoded) => decoded,
            Err(Mp3Error::DecodeError(_)) => continue,
            Err(error) => return Err(failed(error)),
        };
        let spec = *decoded.spec();
        let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
        buffer.copy_interleaved_ref(decoded);
        let channels = spec.channels.count().max(1);
        let mono: Vec<f32> = buffer
            .samples()
            .chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / frame.len() as f32)
            .collect();
        sink(&mono, spec.rate);
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn sentences_keep_abbreviations_and_initials_whole() {
        assert_eq!(sentences("Ask Dr. Who. It is J. Smith, e.g. him! Yes"), [
            "Ask Dr. Who.",
            "It is J. Smith, e.g. him!",
            "Yes"
        ]);
        assert!(sentences("  \n ").is_empty());
    }

    #[test]
    fn a_program_must_say_where_its_words_and_sound_go() {
        let read = |command: Value| Program::read(&json!({ "command": command })).err();
        assert_eq!(read(json!(["piper", "-i", "{text}", "-f", "{file}"])), None);
        assert!(
            read(json!(["piper", "-f", "{file}"]))
                .unwrap()
                .contains("{text}")
        );
        assert!(Program::read(&json!({})).is_err());
    }

    #[test]
    fn a_folder_of_voices_gives_the_ones_to_pick() {
        let dir = tempfile::tempdir().unwrap();
        let read = || {
            let value = json!({
                "kind": "command",
                "command": ["sh", "-m", "{voice}", "-i", "{text}", "-f", "{file}"],
                "voices": dir.path(),
            });
            let store = Store::new(dir.path().join("models"));
            Voice::read("piper", &value, &store).unwrap()
        };
        assert!(read().speaker.check().unwrap().contains(".onnx.json"));
        for file in [
            "b.onnx",
            "b.onnx.json",
            "a.onnx",
            "a.onnx.json",
            "half.onnx",
        ] {
            std::fs::write(dir.path().join(file), "").unwrap();
        }
        let ids: Vec<String> = read().choices.into_iter().map(|(id, _)| id).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(read().speaker.check(), None);
    }

    #[test]
    fn a_service_needs_a_key_unless_it_is_the_users_own() {
        let read = |value: Value| Service::read(&value);
        assert!(read(json!({ "provider": "openai" })).is_err());
        assert!(read(json!({ "url": "http://example.com/v1" })).is_err());
        assert!(
            read(json!({ "url": "http://127.0.0.1:8000/v1" }))
                .unwrap()
                .on_this_computer()
        );
        let service =
            read(json!({ "provider": "openai", "key_env": "K", "voice": "nova" })).unwrap();
        assert!(!service.on_this_computer());
        assert_eq!(service.choices()[0].0, "nova");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_systems_voice_makes_sound() {
        let manner = Manner {
            voice: String::new(),
            language: "en".into(),
            speed: 1.0,
        };
        let (mut loudest, mut length) = (0f32, 0f32);
        Program::system()
            .say(
                "Hello.",
                &manner,
                &Cancel::default(),
                &mut |samples, rate| {
                    length += samples.len() as f32 / rate as f32;
                    loudest = samples
                        .iter()
                        .fold(loudest, |most, sample| most.max(sample.abs()));
                },
            )
            .unwrap();
        assert!(loudest > 0.01 && length > 0.2, "{loudest} {length}");
    }
}
