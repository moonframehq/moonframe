//! sherpa-onnx (`sherpa-onnx-offline`), which runs many open recognizers from
//! ONNX files: Whisper, Zipformer, Parakeet and SenseVoice.
//! Each family is named to it in its own way, so the user only says the
//! folder a model was unpacked in, and its files tell which it is.
//!
//! Settings: `model` (that folder) and `command` (the program, when it is not
//! `sherpa-onnx-offline` on the path).

use {
    super::{Cancel, command::resolve, expand},
    crate::run,
    serde_json::Value,
    std::{
        fs::File,
        io::{Read as _, Seek as _, SeekFrom},
        path::{Path, PathBuf},
        time::Duration,
    },
};

const PROGRAM: &str = "sherpa-onnx-offline";
const TIMEOUT: Duration = Duration::from_secs(120);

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
        words.push(file.to_string_lossy().into_owned());
        let ran = run::run(&self.program, &program, words, cancel, TIMEOUT, &|_| {})?;
        text(&ran.ok(&self.program)?).ok_or_else(|| format!("`{}` gave no text", self.program))
    }
}

/// What it heard: a line of JSON for the one file it was given.
fn text(stdout: &str) -> Option<String> {
    stdout.lines().find_map(|line| {
        let answer: Value = serde_json::from_str(line).ok()?;
        Some(answer.get("text")?.as_str()?.trim().to_owned())
    })
}

/// How much of a model's end holds what it says of itself.
const TAIL: u64 = 64 * 1024;

/// Whether the model in `file` is one of `families`: by what it says of
/// itself (`model_type`, after its graph), else by its folder's name.
fn is_of(file: &Path, families: &[&str]) -> bool {
    let tail = || {
        let mut file = File::open(file).ok()?;
        let start = file.metadata().ok()?.len().saturating_sub(TAIL);
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut tail = Vec::new();
        file.take(TAIL).read_to_end(&mut tail).ok()?;
        let at = tail
            .windows(MODEL_TYPE.len())
            .rposition(|part| part == MODEL_TYPE)?;
        let said = tail.get(at + MODEL_TYPE.len()..)?;
        Some(String::from_utf8_lossy(&said[..said.len().min(48)]).to_lowercase())
    };
    let named = || {
        let folder = file.parent().and_then(Path::file_name).unwrap_or_default();
        folder.to_string_lossy().to_lowercase().replace('-', "_")
    };
    let said = tail().unwrap_or_else(named);
    families.iter().any(|family| said.contains(family))
}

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
            if is_of(&folder.join(encoder), &["encdec", "nemo", "parakeet"]) {
                words.push("--model-type=nemo_transducer".to_owned());
            }
        },
        (Some(encoder), Some(decoder), None) => {
            words.extend([
                at("whisper-encoder", encoder),
                at("whisper-decoder", decoder),
            ]);
        },
        _ => {
            let model = part("model").ok_or_else(|| format!("{shown} holds no model it knows"))?;
            let file = folder.join(model);
            let flag = if is_of(&file, &["sense_voice"]) {
                "sense-voice-model"
            } else if is_of(&file, &["paraformer"]) {
                "paraformer"
            } else {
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
            bytes.extend_from_slice(b"r\x1f\n\nmodel_type\x12\x11");
            bytes.extend_from_slice(says.as_bytes());
            std::fs::write(folder.join(file), bytes).unwrap();
            // Found in the folder it was unpacked in too.
            let word = arguments(dir.path()).unwrap().pop().unwrap();
            word.split_once('=').unwrap().0.to_owned()
        };
        let model = "model.int8.onnx";
        assert_eq!(last(model, "sense_voice_ctc"), "--sense-voice-model");
        assert_eq!(last(model, "paraformer"), "--paraformer");
        assert_eq!(last(model, "EncDecCTCModelBPE"), "--nemo-ctc-model");
        for part in ["decoder.onnx", "joiner.onnx"] {
            std::fs::write(folder.join(part), "").unwrap();
        }
        assert_eq!(last("encoder.onnx", "zipformer2"), "--joiner");
        assert_eq!(last("encoder.onnx", "EncDecRNNTBPEModel"), "--model-type");
    }

    #[test]
    fn its_answer_is_a_line_of_json() {
        let said = "{\"lang\": \"\", \"text\": \" Hello there. \", \"tokens\": []}\n";
        assert_eq!(text(said).as_deref(), Some("Hello there."));
        assert_eq!(text("Hello\n"), None);
    }
}
