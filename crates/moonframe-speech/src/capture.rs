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
        TAIL_FRAMES, Vad, VadStep, WARMUP_FRAMES, loudness, rms,
    },
};

use crate::{
    audio::Audio,
    mic::{Microphone, System, Take},
};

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
