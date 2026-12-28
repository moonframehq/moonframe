//! Finding utterances in 16 kHz mono, without a device: a streaming
//! resampler, and a voice activity detector working on 20 ms frames against
//! a noise floor that follows the room.

use std::collections::VecDeque;

/// The rate utterances come at.
pub const RATE: u32 = 16_000;
/// Samples in a 20 ms frame.
pub const FRAME: usize = RATE as usize / 50;
/// Frames kept from before speech, so its first syllable is heard.
pub const PREROLL_FRAMES: usize = 15;
/// Frames of speech before an utterance counts: 0.3 s.
pub const MIN_SPEECH_FRAMES: usize = 15;
/// Quiet frames that end an utterance: 1.3 s.
pub const PAUSE_FRAMES: usize = 65;
/// How long a start that never reached speech may stay quiet before it is
/// taken for a click or a cough.
const FALSE_START_FRAMES: usize = 25;
/// Quiet kept after the last speech.
pub const TAIL_FRAMES: usize = 15;
/// The longest utterance: two minutes.
pub const MAX_FRAMES: usize = 120 * 50;
/// How far above the noise floor a frame counts as speech, and the quietest
/// level that ever does.
const OVER_FLOOR: f32 = 3.0;
const MIN_SPEECH_LEVEL: f32 = 0.004;
/// Frames heard before deciding anything: the floor starts at the quietest
/// of them, so listening may start in a noisy room, or mid-sentence, whose
/// gaps between syllables are the room's level. Shorter than
/// [`MIN_SPEECH_FRAMES`] plus a gap, and replayed once the floor is known.
pub const WARMUP_FRAMES: usize = 25;

/// The root mean square of `frame`.
pub fn rms(frame: &[f32]) -> f32 {
    if frame.is_empty() {
        return 0.0;
    }
    (frame.iter().map(|sample| sample * sample).sum::<f32>() / frame.len() as f32).sqrt()
}

/// An RMS level on a 60 dB scale, for a meter: -60 dBFS and below is 0, full
/// scale is 1.
pub fn loudness(rms: f32) -> f32 {
    if rms <= 0.0 {
        return 0.0;
    }
    ((20.0 * rms.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

/// A streaming linear resampler. Lowering the rate, it first averages over
/// one output period, so what lies above the new limit folds back much less.
#[derive(Debug)]
pub struct Resampler {
    /// Input samples per output sample.
    step: f64,
    /// Where the next output falls, counted in input samples.
    next: f64,
    /// Input samples filtered so far.
    count: f64,
    previous: f32,
    window: VecDeque<f32>,
    taps: usize,
}

impl Resampler {
    pub fn new(from: u32, to: u32) -> Self {
        let step = f64::from(from.max(1)) / f64::from(to.max(1));
        Self {
            step,
            next: 0.0,
            count: 0.0,
            previous: 0.0,
            window: VecDeque::new(),
            taps: (step.round() as usize).max(1),
        }
    }

    /// Appends to `output` what `input` gives at the new rate.
    pub fn push(&mut self, input: &[f32], output: &mut Vec<f32>) {
        for &sample in input {
            if self.window.len() == self.taps {
                self.window.pop_front();
            }
            self.window.push_back(sample);
            let filtered = self.window.iter().sum::<f32>() / self.window.len() as f32;
            while self.next <= self.count {
                let between = (self.next - (self.count - 1.0)) as f32;
                output.push(self.previous + (filtered - self.previous) * between);
                self.next += self.step;
            }
            self.previous = filtered;
            self.count += 1.0;
            // Keep both counters small so they stay exact over hours.
            if self.count >= 1_048_576.0 {
                self.count -= 1_048_576.0;
                self.next -= 1_048_576.0;
            }
        }
    }
}

/// What a frame changed.
#[derive(Debug, PartialEq)]
pub enum VadStep {
    /// Speech started: an utterance is under way.
    Speaking,
    /// The utterance ended at a pause: its samples.
    Ended(Vec<f32>),
}

/// Finds utterances in a run of 20 ms frames: speech is a frame well above
/// the noise floor, which follows the room while nobody speaks.
#[derive(Debug)]
pub struct Vad {
    /// Quiet frames that end an utterance.
    pause: usize,
    floor: Option<f32>,
    /// The first frames and their levels, until the floor is known.
    warmup: Vec<(Vec<f32>, f32)>,
    /// The last moments before speech, so its first syllable is kept.
    preroll: VecDeque<f32>,
    utterance: Vec<f32>,
    /// Whether an utterance has started, and whether it reached speech.
    started: bool,
    speaking: bool,
    voiced: usize,
    quiet: usize,
    /// Where the last speech frame ended in `utterance`.
    voiced_end: usize,
}

impl Default for Vad {
    fn default() -> Self {
        Self::with_pause(PAUSE_FRAMES)
    }
}

impl Vad {
    /// A detector whose utterances end after `pause` quiet frames.
    pub fn with_pause(pause: usize) -> Self {
        Self {
            pause: pause.max(1),
            floor: None,
            warmup: Vec::new(),
            preroll: VecDeque::new(),
            utterance: Vec::new(),
            started: false,
            speaking: false,
            voiced: 0,
            quiet: 0,
            voiced_end: 0,
        }
    }

    /// Hears one frame of [`FRAME`] samples, whose [`rms`] is `level`.
    pub fn frame(&mut self, frame: &[f32], level: f32) -> Option<VadStep> {
        if self.floor.is_none() {
            self.warmup.push((frame.to_vec(), level));
            if self.warmup.len() < WARMUP_FRAMES {
                return None;
            }
            return self.settle();
        }
        self.step(frame, level)
    }

    /// Sets the floor at the quietest warm-up frame, then hears them all.
    /// Only [`VadStep::Speaking`] can come of so few frames.
    fn settle(&mut self) -> Option<VadStep> {
        let quietest = self
            .warmup
            .iter()
            .map(|(_, level)| *level)
            .fold(f32::INFINITY, f32::min);
        self.floor = Some(if quietest.is_finite() {
            quietest.max(1e-5)
        } else {
            1e-5
        });
        let mut found = None;
        for (frame, level) in std::mem::take(&mut self.warmup) {
            if let Some(step) = self.step(&frame, level) {
                found.get_or_insert(step);
            }
        }
        found
    }

    fn step(&mut self, frame: &[f32], level: f32) -> Option<VadStep> {
        let floor = self.floor.unwrap_or(1e-5);
        let loud = level > (floor * OVER_FLOOR).max(MIN_SPEECH_LEVEL);
        // Fall quickly when the room gets quieter and rise slowly with it;
        // during speech rise slower still, so the pauses between words keep
        // the floor down while a new steady hum stops counting in seconds.
        let weight = match (level < floor, loud) {
            (true, _) => 0.1,
            (false, false) => 0.005,
            (false, true) => 0.001,
        };
        self.floor = Some((floor + (level - floor) * weight).max(1e-5));
        if !self.started {
            if loud {
                self.started = true;
                self.utterance.extend(self.preroll.drain(..));
            } else {
                self.preroll.extend(frame);
                let excess = self.preroll.len().saturating_sub(PREROLL_FRAMES * FRAME);
                self.preroll.drain(..excess);
                return None;
            }
        }
        self.utterance.extend_from_slice(frame);
        if loud {
            self.voiced += 1;
            self.quiet = 0;
            self.voiced_end = self.utterance.len();
        } else {
            self.quiet += 1;
        }
        if !self.speaking {
            if self.voiced >= MIN_SPEECH_FRAMES {
                self.speaking = true;
                return Some(VadStep::Speaking);
            }
            if self.quiet >= FALSE_START_FRAMES {
                self.reset();
            }
            return None;
        }
        if self.quiet >= self.pause || self.utterance.len() >= MAX_FRAMES * FRAME {
            return self.end_now().map(VadStep::Ended);
        }
        None
    }

    /// The utterance so far, if any of it was speech, with the quiet after
    /// it cut short; the detector starts over.
    pub fn end_now(&mut self) -> Option<Vec<f32>> {
        if self.floor.is_none() && !self.warmup.is_empty() {
            self.settle();
        }
        if self.voiced == 0 {
            return None;
        }
        let mut samples = std::mem::take(&mut self.utterance);
        samples.truncate(self.voiced_end + TAIL_FRAMES * FRAME);
        self.reset();
        Some(samples)
    }

    /// Whether speech is under way.
    pub fn speaking(&self) -> bool {
        self.speaking
    }

    /// The noise floor now, as an RMS level.
    pub fn floor(&self) -> Option<f32> {
        self.floor
    }

    fn reset(&mut self) {
        self.utterance.clear();
        self.started = false;
        self.speaking = false;
        self.voiced = 0;
        self.quiet = 0;
        self.voiced_end = 0;
    }
}
