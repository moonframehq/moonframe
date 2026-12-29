//! sherpa-onnx (`sherpa-onnx-offline`), which runs many open recognizers from
//! ONNX files: Whisper, Zipformer, Parakeet, Paraformer and SenseVoice.
//! Each family is named to it in its own way, so the user only says the
//! folder a model was unpacked in, and its files tell which it is.
//!
//! Settings: `model` (that folder) and `command` (the program, when it is not
//! `sherpa-onnx-offline` on the path).

use {
    super::{Cancel, command::resolve, expand},
    crate::run,
    moonframe_voice_core::Wav,
    serde_json::Value,
    std::{
        fs::File,
        io::{Read as _, Seek as _, SeekFrom},
        path::{Path, PathBuf},
        time::Duration,
    },
};

const PROGRAM: &str = "sherpa-onnx-offline";
/// How long it may take over one file.
const TIMEOUT: Duration = Duration::from_secs(120);
/// The most seconds of a file given to Whisper, which hears no more than 29.5
/// of it and says so to nobody.
const WHISPER_SECONDS: u32 = 28;

#[derive(Clone, Debug)]
pub(super) struct Sherpa {
    program: String,
    model: PathBuf,
}

impl Sherpa {
    pub(super) fn read(value: &Value) -> Result<Self, String> {
        let text = |key: &str| {
            let text = value.get(key).and_then(Value::as_str).map(str::trim);
            text.filter(|text| !text.is_empty()).map(expand)
        };
        Ok(Self {
            program: text("command").unwrap_or_else(|| PROGRAM.to_owned()),
            model: text("model")
                .ok_or("needs `model`, the folder of one")?
                .into(),
        })
    }

    pub(super) fn check(&self) -> Option<String> {
        if resolve(&self.program).is_none() {
            return Some(format!("`{}` isn't installed", self.program));
        }
        arguments(&self.model).err()
    }

    pub(super) fn transcribe(&self, file: &Path, cancel: &Cancel) -> Result<String, String> {
        let program =
            resolve(&self.program).ok_or_else(|| format!("`{}` isn't installed", self.program))?;
        let mut words = arguments(&self.model)?;
        let whisper = words.iter().any(|word| word.starts_with(WHISPER));
        // Kept until it has read them.
        let pieces = if whisper {
            Some(Pieces::of(file)?)
        } else {
            None
        };
        let files = match &pieces {
            Some(pieces) if !pieces.files.is_empty() => pieces.files.as_slice(),
            _ => &[file.to_owned()],
        };
        words.extend(files.iter().map(|file| file.to_string_lossy().into_owned()));
        let many = u32::try_from(files.len()).unwrap_or(1);
        let ran = run::run(
            &self.program,
            &program,
            words,
            cancel,
            TIMEOUT * many,
            &|_| {},
        )?;
        text(&ran.ok(&self.program)?, files.len())
            .ok_or_else(|| format!("`{}` gave no text", self.program))
    }
}

/// A recording in files short enough for Whisper; none when it is itself.
struct Pieces {
    files: Vec<PathBuf>,
    _folder: Option<tempfile::TempDir>,
}

impl Pieces {
    fn of(file: &Path) -> Result<Self, String> {
        let audio =
            std::fs::read(file).map_err(|error| format!("Could not read the take: {error}"))?;
        let pieces = Wav::parse(&audio)
            .map_err(|error| error.to_string())?
            .pieces(WHISPER_SECONDS);
        if pieces.len() < 2 {
            return Ok(Self {
                files: Vec::new(),
                _folder: None,
            });
        }
        let failed = |error: std::io::Error| format!("Could not cut the take: {error}");
        let folder = tempfile::Builder::new()
            .prefix("moonframe-voice-")
            .tempdir()
            .map_err(failed)?;
        let mut files = Vec::new();
        for (at, piece) in pieces.iter().enumerate() {
            let file = folder.path().join(format!("{at}.wav"));
            std::fs::write(&file, piece.to_bytes()).map_err(failed)?;
            files.push(file);
        }
        Ok(Self {
            files,
            _folder: Some(folder),
        })
    }
}

/// What it heard: a line of JSON for each of the `files` it was given, in
/// their order. None unless all are there, as half of it reads as whole.
fn text(stdout: &str, files: usize) -> Option<String> {
    let heard: Vec<String> = (stdout.lines())
        .filter_map(|line| {
            let answer: Value = serde_json::from_str(line).ok()?;
            Some(answer.get("text")?.as_str()?.trim().to_owned())
        })
        .collect();
    let said: Vec<&str> = (heard.iter().map(String::as_str))
        .filter(|text| !text.is_empty())
        .collect();
    (heard.len() == files).then(|| said.join(" "))
}

/// How much of a model's end holds what it says of itself.
const TAIL: u64 = 64 * 1024;

/// What the model in `file` says it is: its `model_type`, after its graph.
fn said(file: &Path) -> Option<String> {
    let mut file = File::open(file).ok()?;
    let start = file.metadata().ok()?.len().saturating_sub(TAIL);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    file.take(TAIL).read_to_end(&mut tail).ok()?;
    let at = tail
        .windows(MODEL_TYPE.len())
        .rposition(|part| part == MODEL_TYPE)?;
    // Its value as Protocol Buffers write it: a tag, its length and itself.
    let [0x12, length, value @ ..] = tail.get(at + MODEL_TYPE.len()..)? else {
        return None;
    };
    let value = value.get(..usize::from(*length))?;
    Some(String::from_utf8_lossy(value).into_owned())
}

/// The kind of model in `file`: what it says it is, else its folder's name.
struct Family {
    name: String,
    /// It said so itself.
    sure: bool,
}

impl Family {
    fn of(file: &Path) -> Self {
        if let Some(name) = said(file) {
            return Self { name, sure: true };
        }
        let folder = file.parent().and_then(Path::file_name).unwrap_or_default();
        Self {
            name: folder.to_string_lossy().into_owned(),
            sure: false,
        }
    }

    fn is(&self, families: &[&str]) -> bool {
        let name = self.name.to_lowercase().replace('-', "_");
        families.iter().any(|family| name.contains(family))
    }

    fn unknown(&self) -> String {
        format!(
            "This engine does not know its kind of model, {}: use a Whisper, Zipformer, Parakeet, Paraformer or SenseVoice one",
            self.name
        )
    }
}

/// How the argument naming a Whisper model's first file begins.
const WHISPER: &str = "--whisper-encoder=";
/// Kinds in the same two files as Whisper's, which it is told of otherwise.
const NOT_WHISPER: [&str; 3] = ["canary", "fire_red", "cohere"];
const MODEL_TYPE: &[u8] = b"model_type";

/// Where the model is: `folder`, or the first folder in it that holds one, as
/// unpacking a model there leaves it.
fn unpacked(folder: &Path) -> PathBuf {
    let holds = |folder: &Path| {
        let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
        (files.map(|entry| entry.file_name()))
            .any(|name| name.to_string_lossy().ends_with("tokens.txt"))
    };
    if holds(folder) {
        return folder.to_owned();
    }
    let within = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut within: Vec<PathBuf> = within.map(|entry| entry.path()).collect();
    within.sort();
    (within.into_iter().find(|within| holds(within))).unwrap_or_else(|| folder.to_owned())
}

/// The arguments that name the model in `folder`.
fn arguments(folder: &Path) -> Result<Vec<String>, String> {
    let folder = &unpacked(folder);
    let shown = folder.display();
    let mut files: Vec<String> = std::fs::read_dir(folder)
        .map_err(|_| format!("Unpack a sherpa-onnx model in {shown}"))?
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    files.sort();
    // The smaller of two copies: as good for speech, and faster.
    let part = |name: &str| {
        let has = |file: &&String| file.ends_with(".onnx") && file.contains(name);
        let small = files.iter().filter(has).find(|file| file.contains("int8"));
        small.or_else(|| files.iter().find(has))
    };
    let at = |flag: &str, file: &str| format!("--{flag}={}", folder.join(file).display());
    let tokens = (files.iter())
        .find(|file| file.ends_with("tokens.txt"))
        .ok_or_else(|| format!("{shown} has no tokens.txt"))?;
    let mut words = vec![at("tokens", tokens)];
    match (part("encoder"), part("decoder"), part("joiner")) {
        (Some(encoder), Some(decoder), Some(joiner)) => {
            words.extend([
                at("encoder", encoder),
                at("decoder", decoder),
                at("joiner", joiner),
            ]);
            // NVIDIA's are read another way than Zipformer's.
            if Family::of(&folder.join(encoder)).is(&["encdec", "nemo", "parakeet"]) {
                words.push("--model-type=nemo_transducer".to_owned());
            }
        },
        (Some(encoder), Some(decoder), None) => {
            let family = Family::of(&folder.join(encoder));
            if !family.is(&["whisper"]) && (family.sure || family.is(&NOT_WHISPER)) {
                return Err(family.unknown());
            }
            words.extend([
                at("whisper-encoder", encoder),
                at("whisper-decoder", decoder),
            ]);
        },
        _ => {
            let model = part("model").ok_or_else(|| format!("{shown} holds no model it knows"))?;
            let family = Family::of(&folder.join(model));
            let flag = if family.is(&["sense_voice"]) {
                "sense-voice-model"
            } else if family.is(&["paraformer"]) {
                "paraformer"
            } else if family.sure && !family.is(&["encdec", "ctc", "tdnn"]) {
                return Err(family.unknown());
            } else {
                // Any with this kind of output: it reads which from the file.
                "nemo-ctc-model"
            };
            words.push(at(flag, model));
        },
    }
    Ok(words)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn named(folder: &str, files: &[&str]) -> Result<Vec<String>, String> {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join(folder);
        std::fs::create_dir(&folder).unwrap();
        for file in files {
            std::fs::write(folder.join(file), "").unwrap();
        }
        let within = folder.join("").display().to_string();
        arguments(&folder)
            .map(|words| words.iter().map(|word| word.replace(&within, "")).collect())
            .map_err(|problem| problem.replace(&folder.display().to_string(), "it"))
    }

    #[test]
    fn a_folder_s_files_tell_which_model_it_is() {
        let whisper = [
            "tiny.en-decoder.int8.onnx",
            "tiny.en-decoder.onnx",
            "tiny.en-encoder.int8.onnx",
            "tiny.en-encoder.onnx",
            "tiny.en-tokens.txt",
        ];
        assert_eq!(named("sherpa-onnx-whisper-tiny.en", &whisper).unwrap(), [
            "--tokens=tiny.en-tokens.txt",
            "--whisper-encoder=tiny.en-encoder.int8.onnx",
            "--whisper-decoder=tiny.en-decoder.int8.onnx",
        ]);
        let parts = ["encoder.onnx", "decoder.onnx", "joiner.onnx", "tokens.txt"];
        let zipformer = named("sherpa-onnx-zipformer-en", &parts).unwrap();
        assert_eq!(zipformer.last().unwrap(), "--joiner=joiner.onnx");
        let parakeet = named("sherpa-onnx-nemo-parakeet-tdt", &parts).unwrap();
        assert_eq!(parakeet.last().unwrap(), "--model-type=nemo_transducer");
        let sense = named("sherpa-onnx-sense-voice", &[
            "model.int8.onnx",
            "tokens.txt",
        ]);
        assert_eq!(
            sense.unwrap().last().unwrap(),
            "--sense-voice-model=model.int8.onnx"
        );
        assert_eq!(named("empty", &[]).unwrap_err(), "it has no tokens.txt");
        assert!(named("half", &["tokens.txt"]).is_err());
        assert!(arguments(Path::new("/nowhere")).is_err());
    }

    #[test]
    fn a_model_tells_its_family_whatever_its_folder_is_called() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("unpacked-here");
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("tokens.txt"), "").unwrap();
        let last = |file: &str, says: &str| {
            let mut bytes = vec![0; 100_000];
            bytes.extend_from_slice(b"r\x1f\n\nmodel_type\x12");
            bytes.push(u8::try_from(says.len()).unwrap());
            bytes.extend_from_slice(says.as_bytes());
            bytes.extend_from_slice(b"r\x10\n\x07comment\x12\x07whisper");
            std::fs::write(folder.join(file), bytes).unwrap();
            // Found in the folder it was unpacked in too.
            let word = arguments(dir.path())?.pop().unwrap();
            Ok::<_, String>(word.split_once('=').unwrap().0.to_owned())
        };
        let model = "model.int8.onnx";
        let known = |file, says, flag: &str| assert_eq!(last(file, says).unwrap(), flag);
        let unknown = |file, says: &str| assert!(last(file, says).unwrap_err().contains(says));
        known(model, "sense_voice_ctc", "--sense-voice-model");
        known(model, "paraformer", "--paraformer");
        known(model, "EncDecCTCModelBPE", "--nemo-ctc-model");
        known(model, "zipformer2_ctc", "--nemo-ctc-model");
        unknown(model, "dolphin");
        std::fs::write(folder.join("decoder.onnx"), "").unwrap();
        known("encoder.onnx", "whisper-tiny.en", "--whisper-decoder");
        unknown("encoder.onnx", "EncDecMultiTaskModel");
        std::fs::write(folder.join("joiner.onnx"), "").unwrap();
        known("encoder.onnx", "zipformer2", "--joiner");
        known("encoder.onnx", "EncDecRNNTBPEModel", "--model-type");
        let parts = ["encoder.onnx", "decoder.onnx", "tokens.txt"];
        assert!(named("sherpa-onnx-fire-red-asr-large", &parts).is_err());
        assert!(named("mine", &parts).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn whisper_hears_all_of_a_long_take() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        // Answers with the size of each recording, as the real one does with
        // its words: a line for each.
        let program = dir.path().join("sherpa");
        let script = "#!/bin/sh\nfor word; do case $word in *.wav) echo \"{\\\"text\\\": \\\"$(($(wc -c < \"$word\")))\\\"}\";; esac; done\n";
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        for file in ["encoder.onnx", "decoder.onnx", "tokens.txt"] {
            std::fs::write(dir.path().join(file), "").unwrap();
        }
        let take = dir.path().join("take.wav");
        let sizes = |seconds: usize| -> Vec<usize> {
            let wav = Wav::new(16_000, vec![900; 16_000 * seconds]);
            std::fs::write(&take, wav.to_bytes()).unwrap();
            let sherpa = Sherpa {
                program: program.display().to_string(),
                model: dir.path().to_owned(),
            };
            let heard = sherpa.transcribe(&take, &Cancel::default()).unwrap();
            heard.split(' ').map(|size| size.parse().unwrap()).collect()
        };
        let bytes = |seconds: usize| 32_000 * seconds;
        assert_eq!(sizes(20), [bytes(20) + 44]);
        let long = sizes(75);
        assert!(long.len() > 2 && long.iter().all(|size| *size <= bytes(28) + 44));
        assert_eq!(long.iter().map(|size| size - 44).sum::<usize>(), bytes(75));
    }

    /// `SHERPA=program SHERPA_MODEL=folder SHERPA_WAV=file cargo test
    /// -p moonframe-speech the_real_sherpa -- --ignored --nocapture`
    #[test]
    #[ignore = "needs sherpa-onnx, a model and a recording"]
    fn the_real_sherpa_hears_a_recording() {
        let from = |name: &str| std::env::var(name).unwrap();
        let sherpa = Sherpa {
            program: from("SHERPA"),
            model: from("SHERPA_MODEL").into(),
        };
        assert_eq!(sherpa.check(), None);
        let heard = sherpa.transcribe(Path::new(&from("SHERPA_WAV")), &Cancel::default());
        println!("{}", heard.unwrap());
    }

    #[test]
    fn its_answer_is_a_line_of_json() {
        let said = "{\"lang\": \"\", \"text\": \" Hello there. \", \"tokens\": []}\n";
        assert_eq!(text(said, 1).as_deref(), Some("Hello there."));
        assert_eq!(text("Hello\n", 1), None);
        let more = format!("{said}{{\"text\": \"\"}}\n{{\"text\": \"And bye.\"}}\n");
        assert_eq!(text(&more, 3).as_deref(), Some("Hello there. And bye."));
        assert_eq!(text(said, 2), None);
    }
}
