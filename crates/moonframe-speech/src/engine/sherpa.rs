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

/// The arguments that name the model in `folder`.
fn arguments(folder: &Path) -> Result<Vec<String>, String> {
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
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            if ["nemo", "parakeet"].iter().any(|one| name.contains(one)) {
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
            let name = folder.file_name().unwrap_or_default().to_string_lossy();
            let flag = if name.contains("sense-voice") {
                "sense-voice-model"
            } else if name.contains("paraformer") {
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
        let within = format!("{}/", folder.display());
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
    fn its_answer_is_a_line_of_json() {
        let said = "{\"lang\": \"\", \"text\": \" Hello there. \", \"tokens\": []}\n";
        assert_eq!(text(said).as_deref(), Some("Hello there."));
        assert_eq!(text("Hello\n"), None);
    }
}
