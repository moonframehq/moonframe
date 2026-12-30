//! The microphone for an app's own Rust, two ways:
//! - [`Recorder`], a manual take: it records until the app ends it (a
//!   button let go, a second tap), as the `speech` provider does.
//! - [`Listener`], hands-free: it hears each utterance end by itself at a
//!   pause, found against an adaptive noise floor ([`Vad`]), and hands it
//!   over as 16 kHz mono [`Wav`](moonframe_voice_core::Wav).
//!
//! Either result goes to an engine: `cloud::transcribe`, or a
//! [`SpeechEngine`](crate::SpeechEngine) with the take written to a file.

mod listen;

#[cfg(feature = "talk")]
pub(crate) use listen::passing;
pub use {
    listen::{Heard, Listener},
    moonkit_voice::vad::{
        FRAME, MAX_FRAMES, MIN_SPEECH_FRAMES, PAUSE_FRAMES, PREROLL_FRAMES, RATE, Resampler,
        TAIL_FRAMES, VadStep, WARMUP_FRAMES, loudness, rms,
    },
};

use crate::{
    audio::Audio,
    mic::{Microphone, System, Take},
};

/// Adaptive voice detector. The default detector replays the first
/// [`WARMUP_FRAMES`] frames after learning the room's noise floor.
#[derive(Debug, Default)]
pub struct Vad(moonkit_voice::vad::Vad);

impl Vad {
    /// End an utterance after `pause` quiet frames.
    #[must_use]
    pub fn with_pause(pause: usize) -> Self {
        Self(moonkit_voice::vad::Vad::with_pause(pause))
    }

    /// Use the first frame as the noise floor without a warm-up.
    #[must_use]
    pub fn immediate() -> Self {
        Self(moonkit_voice::vad::Vad::immediate())
    }

    /// Hear [`FRAME`] samples with the given [`rms`] level. Slices of any
    /// other length are ignored without advancing the detector.
    pub fn frame(&mut self, frame: &[f32], level: f32) -> Option<VadStep> {
        self.0.frame(frame.try_into().ok()?, level)
    }

    /// Finish the current utterance without waiting for a pause.
    pub fn end_now(&mut self) -> Option<Vec<f32>> {
        self.0.end_now()
    }

    /// Whether the detector has confirmed speech.
    pub fn speaking(&self) -> bool {
        self.0.speaking()
    }

    /// The current noise floor, once known.
    pub fn floor(&self) -> Option<f32> {
        self.0.floor()
    }
}

/// Why the microphone gave nothing.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("No microphone is available")]
    NoDevice,
    #[error("{0}")]
    Device(String),
    #[error("Could not start listening: {0}")]
    Thread(#[from] std::io::Error),
}

/// A manual take from the default microphone. Dropping it throws it away.
pub struct Recorder {
    take: Box<dyn Take>,
}

impl Recorder {
    /// Starts recording, for at most `max_seconds`. Opening the device may
    /// take a moment: call it off the window's thread.
    pub fn start(max_seconds: u32) -> Result<Self, CaptureError> {
        Self::start_with(&System, max_seconds)
    }

    /// Starts recording from `microphone`, a test's or the system's.
    pub fn start_with(microphone: &dyn Microphone, max_seconds: u32) -> Result<Self, CaptureError> {
        let take = microphone
            .open(max_seconds.max(1))
            .map_err(CaptureError::Device)?;
        Ok(Self { take })
    }

    /// How loud it is now, from 0 to 1.
    pub fn level(&self) -> f32 {
        self.take.level()
    }

    /// Why it stopped, once the device failed.
    pub fn problem(&self) -> Option<String> {
        self.take.problem()
    }

    /// Ends the take and hands over what it heard, at the device's rate:
    /// [`Audio::to_wav`] makes it the 16 kHz WAV engines take.
    pub fn finish(self) -> Audio {
        self.take.finish()
    }
}
