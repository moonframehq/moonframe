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

/// How far before the longest it takes a cut may be, in 16 kHz samples.
#[cfg(feature = "parakeet")]
const CUT_WITHIN: usize = 5 * 16_000;
/// How long a quiet moment to cut in is: 0.2 s.
#[cfg(feature = "parakeet")]
const QUIET: usize = 16_000 / 5;

/// `samples` in parts of at most `max`, each cut in the quietest moment of
/// its last seconds, so no word is halved.
#[cfg(feature = "parakeet")]
fn parts(mut samples: &[f32], max: usize) -> Vec<&[f32]> {
    let mut parts = Vec::new();
    while samples.len() > max {
        let from = max.saturating_sub(CUT_WITHIN);
        let loud = |at: usize| -> f32 {
            let moment = &samples[at..(at + QUIET).min(max)];
            moment.iter().map(|sample| sample * sample).sum()
        };
        let last = max.saturating_sub(QUIET).max(from);
        let quietest = (from..=last)
            .step_by(QUIET / 10)
            .min_by(|one, other| loud(*one).total_cmp(&loud(*other)));
        let cut = quietest.map_or(max, |at| (at + QUIET / 2).min(max));
        let (part, rest) = samples.split_at(cut);
        parts.push(part);
        samples = rest;
    }
    if !samples.is_empty() {
        parts.push(samples);
    }
    parts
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
        for part in parts(samples, MAX_HEARD) {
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

#[cfg(all(test, feature = "parakeet"))]
mod tests {
    use super::*;

    #[test]
    fn a_long_take_is_cut_where_nobody_talks() {
        // 70 s of talk with a breath at 27 s and another at 52 s.
        let mut samples = vec![0.3; 70 * 16_000];
        let breaths = [27 * 16_000, 52 * 16_000];
        for breath in breaths {
            samples[breath..breath + 8_000].fill(0.001);
        }
        let cut = parts(&samples, MAX_HEARD);
        assert!(cut.iter().all(|part| part.len() <= MAX_HEARD));
        assert_eq!(cut.concat(), samples, "nothing is lost");
        let mut at = 0;
        for (part, breath) in cut.iter().zip(breaths) {
            at += part.len();
            assert!((breath..breath + 8_000).contains(&at), "{at}");
        }
    }

    #[test]
    fn a_take_it_can_hear_at_once_stays_whole() {
        let short = vec![0.3; MAX_HEARD];
        assert_eq!(parts(&short, MAX_HEARD).len(), 1);
        assert!(parts(&[], MAX_HEARD).is_empty());
        // Loud all along, it is still cut.
        let long = vec![0.3; MAX_HEARD * 3 + 1];
        assert!(
            parts(&long, MAX_HEARD)
                .iter()
                .all(|part| part.len() <= MAX_HEARD)
        );
    }
}
