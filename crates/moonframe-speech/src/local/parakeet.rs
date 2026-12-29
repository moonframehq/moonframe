//! Parakeet TDT 0.6B v3 and Supertonic 3, in Mario Zechner's `speech-engine`
//! (MIT, <https://github.com/badlogic/pi-roam-voice>): one hears, the other
//! reads. No key and no service. They hold about 1 GB of memory between them.

use super::ModelFile;
#[cfg(feature = "talk")]
use speech_engine::Sentence;
#[cfg(feature = "parakeet")]
use {super::MAX_HEARD, crate::Cancel};
#[cfg(any(feature = "parakeet", feature = "talk"))]
use {super::Store, std::sync::atomic::AtomicBool};

/// The files below `folder` of all the engine needs: `parakeet` or
/// `supertonic3`.
pub(super) fn files(folder: &str) -> Vec<ModelFile> {
    speech_engine::MODELS
        .iter()
        .filter(|file| file.path.split('/').next() == Some(folder))
        .map(|file| ModelFile {
            path: file.path.to_owned(),
            url: file.url.to_owned(),
            size: file.size,
            sha256: file.sha256.to_owned(),
        })
        .collect()
}

#[cfg(feature = "parakeet")]
impl Store {
    pub(super) fn stt(&self) -> Result<std::sync::Arc<dyn speech_engine::Stt>, String> {
        self.slot(&self.parakeet, &self.parakeet_files(), |dir| {
            speech_engine::load_stt(dir)
                .map(Into::into)
                .map_err(|error| format!("The recognizer could not load: {error:#}"))
        })
    }

    pub(super) fn hear(&self, samples: &[f32], cancel: &Cancel) -> Result<String, String> {
        let engine = self.stt()?;
        let mut words = Vec::new();
        for part in samples.chunks(MAX_HEARD) {
            if cancel.is_set() {
                return Err("Cancelled".into());
            }
            let text = engine
                .transcribe(part, &AtomicBool::new(false))
                .map_err(|error| format!("The recognizer failed: {error:#}"))?;
            words.extend(text.filter(|text| !text.is_empty()));
        }
        Ok(words.join(" "))
    }
}

#[cfg(feature = "talk")]
impl Store {
    pub(crate) fn tts(&self) -> Result<std::sync::Arc<dyn speech_engine::Tts>, String> {
        self.slot(&self.supertonic, &self.voice_files(), |dir| {
            speech_engine::load_tts(dir)
                .map(Into::into)
                .map_err(|error| format!("The voice could not load: {error:#}"))
        })
    }

    /// Reads `sentence` into `sink`, in 44.1 kHz pieces as they are ready.
    pub(crate) fn say(
        &self,
        sentence: &Sentence<'_>,
        stop: &AtomicBool,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<(), String> {
        self.tts()?
            .say(sentence, stop, sink)
            .map_err(|error| format!("The voice failed: {error:#}"))
    }
}
