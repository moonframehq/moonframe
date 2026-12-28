//! The recognizer and the voices that run on this computer's processor:
//! Parakeet TDT 0.6B v3 and Supertonic 3, in Mario Zechner's `speech-engine`
//! (MIT, <https://github.com/badlogic/pi-roam-voice>). No key and no
//! service. They hold about 1 GB of memory, so they load as a conversation
//! starts and go once nobody has talked for a while.

use {
    super::models::Models,
    crate::{Cancel, Shared, SpeechEngine},
    moonframe_voice_core::Wav,
    speech_engine::{Sentence, Stt, Tts},
    std::{
        path::Path,
        sync::{Arc, Mutex, atomic::AtomicBool},
        time::{Duration, Instant},
    },
};

/// How long the models stay in memory unused.
pub(super) const IDLE: Duration = Duration::from_secs(600);
/// The longest the recognizer takes at once, in 16 kHz samples.
const MAX_HEARD: usize = 30 * 16_000;
pub(super) const NOT_READY: &str = "Download the voice models first";

pub(super) struct Local {
    pub(super) models: Arc<Models>,
    stt: Mutex<Option<Arc<dyn Stt>>>,
    tts: Mutex<Option<Arc<dyn Tts>>>,
    used: Shared<Instant>,
}

impl Local {
    pub(super) fn new(models: Arc<Models>) -> Arc<Self> {
        Arc::new(Self {
            models,
            stt: Mutex::default(),
            tts: Mutex::default(),
            used: Shared::new(Instant::now().into()),
        })
    }

    fn slot<T: ?Sized>(
        &self,
        slot: &Mutex<Option<Arc<T>>>,
        load: impl FnOnce(&Path) -> Result<Box<T>, String>,
    ) -> Result<Arc<T>, String> {
        if !self.models.ready() {
            return Err(NOT_READY.into());
        }
        *crate::lock(&self.used) = Instant::now();
        let mut held = crate::lock(slot);
        if let Some(engine) = held.as_ref() {
            return Ok(Arc::clone(engine));
        }
        let engine: Arc<T> = load(self.models.dir())?.into();
        *held = Some(Arc::clone(&engine));
        Ok(engine)
    }

    pub(super) fn stt(&self) -> Result<Arc<dyn Stt>, String> {
        self.slot(&self.stt, |dir| {
            speech_engine::load_stt(dir)
                .map_err(|error| format!("The recognizer could not load: {error:#}"))
        })
    }

    pub(super) fn tts(&self) -> Result<Arc<dyn Tts>, String> {
        self.slot(&self.tts, |dir| {
            speech_engine::load_tts(dir)
                .map_err(|error| format!("The voice could not load: {error:#}"))
        })
    }

    /// Whether either takes up memory.
    pub(super) fn loaded(&self) -> bool {
        // One held is loading now.
        self.stt.try_lock().map_or(true, |slot| slot.is_some())
            || self.tts.try_lock().map_or(true, |slot| slot.is_some())
    }

    /// Lets both go: what is running keeps its own until it is done.
    pub(super) fn unload(&self) {
        crate::lock(&self.stt).take();
        crate::lock(&self.tts).take();
    }

    /// Lets both go once unused for [`IDLE`].
    pub(super) fn rest(&self) {
        if crate::lock(&self.used).elapsed() >= IDLE && self.loaded() {
            self.unload();
        }
    }

    /// Reads `text` with `voice` into `sink`, in 44.1 kHz pieces as they
    /// are ready.
    pub(super) fn say(
        &self,
        text: &str,
        voice: &str,
        language: &str,
        speed: f32,
        stop: &AtomicBool,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<(), String> {
        let sentence = Sentence {
            text,
            voice,
            speed,
            language,
            seed: None,
        };
        self.tts()?
            .say(&sentence, stop, sink)
            .map_err(|error| format!("The voice failed: {error:#}"))
    }
}

/// The recognizer as an engine beside the settings' own.
pub(super) struct Recognizer(pub(super) Arc<Local>);

impl SpeechEngine for Recognizer {
    fn status(&self) -> Result<(), String> {
        if self.0.models.ready() {
            Ok(())
        } else {
            Err(NOT_READY.into())
        }
    }

    fn transcribe(&self, wav: &Path, cancel: &Cancel) -> Result<String, String> {
        let bytes = std::fs::read(wav).map_err(|error| error.to_string())?;
        let wav = Wav::parse(&bytes).map_err(|error| error.to_string())?;
        let samples: Vec<f32> = wav
            .samples
            .iter()
            .map(|sample| f32::from(*sample) / 32768.0)
            .collect();
        let engine = self.0.stt()?;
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

    fn remote(&self) -> bool {
        false
    }
}
