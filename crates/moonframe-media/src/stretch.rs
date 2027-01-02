//! Pitch-preserving time-stretching for variable-speed playback (WSOLA with
//! 50% Hann overlap-add). Keeps audio intelligible at common review speeds
//! (`0.5×`–`2.0×`) without requiring FFmpeg's `libavfilter`, while muting
//! cleanly outside that range.

use std::collections::VecDeque;

/// Slowest supported playback speed.
pub const MIN_RATE: f64 = 0.25;
/// Fastest supported playback speed.
pub const MAX_RATE: f64 = 4.0;
/// Slowest speed at which audio is time-stretched rather than muted.
pub const MIN_AUDIO_RATE: f64 = 0.5;
/// Fastest speed at which audio is time-stretched rather than muted.
pub const MAX_AUDIO_RATE: f64 = 2.0;

/// Clamps a requested playback speed to `[MIN_RATE, MAX_RATE]`, falling back
/// to `1.0` for non-finite or non-positive values.
pub fn clamp_rate(rate: f64) -> f64 {
    if !rate.is_finite() || rate <= 0. {
        return 1.0;
    }
    rate.clamp(MIN_RATE, MAX_RATE)
}

/// Whether audio should be stretched and played at `rate` (otherwise muted).
pub fn audible_rate(rate: f64) -> bool {
    (MIN_AUDIO_RATE..=MAX_AUDIO_RATE).contains(&rate)
}

/// Stateful 50% Hann-windowed WSOLA time-stretcher over interleaved `f32` audio.
pub struct Stretch {
    channels: usize,
    win: usize,
    hop: usize,
    search: usize,
    corr: usize,
    hann: Vec<f32>,
    /// Interleaved input samples not yet discarded.
    input: VecDeque<f32>,
    /// Interleaved output samples ready to read.
    output: VecDeque<f32>,
    /// Second half of the previous Hann-windowed grain, length `hop * channels`.
    tail: Vec<f32>,
    /// Natural continuation of the previous grain (mono) for WSOLA matching.
    natural: Vec<f32>,
    /// Next nominal grain start in `input`, in frames.
    cursor: f64,
    started: bool,
}

impl Stretch {
    pub fn new(sample_rate: u32, channels: u16) -> Self {
        let channels = usize::from(channels.max(1));
        // ~20 ms window, even, so `hann[i] + hann[i + hop] == 1.0`.
        let win = (((sample_rate / 50) as usize) & !1).clamp(64, 4096);
        let hop = win / 2;
        let search = (hop / 4).max(8);
        let corr = (hop / 4).clamp(16, 128);
        let hann = (0..win)
            .map(|i| {
                let phase = std::f64::consts::TAU * i as f64 / win as f64;
                (0.5 * (1.0 - phase.cos())) as f32
            })
            .collect();
        Self {
            channels,
            win,
            hop,
            search,
            corr,
            hann,
            input: VecDeque::new(),
            output: VecDeque::new(),
            tail: vec![0.; hop * channels],
            natural: vec![0.; corr],
            cursor: 0.,
            started: false,
        }
    }

    pub fn reset(&mut self) {
        self.input.clear();
        self.output.clear();
        self.tail.fill(0.);
        self.natural.fill(0.);
        self.cursor = 0.;
        self.started = false;
    }

    /// Output frames currently ready to drain.
    pub fn available(&self) -> usize {
        self.output.len() / self.channels
    }

    /// Appends interleaved input frames and synthesizes as many hops as ready
    /// at playback speed `speed`.
    pub fn push(&mut self, samples: &[f32], speed: f64) {
        self.input.extend(samples);
        self.synthesize(speed);
    }

    /// Drains up to `frames` interleaved output frames, padding with silence
    /// only if fewer were produced (e.g. at end-of-stream).
    pub fn take(&mut self, frames: usize) -> Vec<f32> {
        let wanted = frames * self.channels;
        let have = wanted.min(self.output.len());
        let mut out: Vec<f32> = self.output.drain(..have).collect();
        out.resize(wanted, 0.);
        out
    }

    /// Minimum additional input frames needed before another hop can run.
    pub fn needed(&self) -> usize {
        let have = self.input.len() / self.channels;
        let need = self.cursor.ceil().max(0.) as usize + self.search + self.win + self.corr;
        need.saturating_sub(have)
    }

    fn synthesize(&mut self, speed: f64) {
        let speed = clamp_rate(speed).clamp(MIN_AUDIO_RATE, MAX_AUDIO_RATE);
        let ch = self.channels;
        loop {
            let have = self.input.len() / ch;
            let nominal = self.cursor.round().max(0.) as usize;
            let required = nominal + self.search + self.win + self.corr;
            if have < required {
                break;
            }
            let pos = if !self.started {
                0
            } else {
                self.best_offset(nominal, have)
            };
            if !self.started {
                self.started = true;
                // First half outputs directly so playback starts cleanly at t=0.
                for i in 0..self.hop {
                    for c in 0..ch {
                        self.output.push_back(self.sample(pos + i, c));
                    }
                }
            } else {
                for i in 0..self.hop {
                    let w = self.hann[i];
                    for c in 0..ch {
                        let mixed = self.tail[i * ch + c] + self.sample(pos + i, c) * w;
                        self.output.push_back(mixed.clamp(-1., 1.));
                    }
                }
            }
            for i in 0..self.hop {
                let w = self.hann[self.hop + i];
                for c in 0..ch {
                    self.tail[i * ch + c] = self.sample(pos + self.hop + i, c) * w;
                }
            }
            // Save the natural mono continuation after this grain's first hop.
            let next = pos + self.hop;
            for i in 0..self.corr {
                self.natural[i] = self.mono(next + i);
            }
            self.cursor += self.hop as f64 * speed;
            // Discard input frames far enough behind `cursor` and `search`.
            let drop_frames = (self.cursor.floor() as usize).saturating_sub(self.search + 2);
            if drop_frames > 0 {
                let drop_samples = (drop_frames * ch).min(self.input.len());
                self.input.drain(..drop_samples);
                self.cursor -= (drop_samples / ch) as f64;
            }
        }
    }

    fn best_offset(&self, nominal: usize, have: usize) -> usize {
        let min_pos = nominal.saturating_sub(self.search);
        let max_pos = (nominal + self.search).min(have.saturating_sub(self.win + self.corr));
        let mut best_pos = nominal.clamp(min_pos, max_pos);
        let mut best_score = f32::NEG_INFINITY;
        // Stride 4 keeps WSOLA search under ~10 µs per 10 ms hop.
        let mut cand = min_pos;
        while cand <= max_pos {
            let mut dot = 0f32;
            let mut norm_a = 0f32;
            let mut norm_b = 0f32;
            for i in (0..self.corr).step_by(2) {
                let a = self.natural[i];
                let b = self.mono(cand + i);
                dot += a * b;
                norm_a += a * a;
                norm_b += b * b;
            }
            let denom = (norm_a * norm_b).sqrt();
            let score = if denom > 1e-6 {
                dot / denom
            } else {
                0.
            };
            if score > best_score {
                best_score = score;
                best_pos = cand;
            }
            cand += 4;
        }
        best_pos
    }

    fn sample(&self, frame: usize, channel: usize) -> f32 {
        self.input
            .get(frame * self.channels + channel)
            .copied()
            .unwrap_or(0.)
    }

    fn mono(&self, frame: usize) -> f32 {
        let mut sum = 0f32;
        for c in 0..self.channels {
            sum += self.sample(frame, c);
        }
        sum / self.channels as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sine(rate: u32, freq: f64, frames: usize, channels: usize) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames * channels);
        for i in 0..frames {
            let sample = (std::f64::consts::TAU * freq * i as f64 / f64::from(rate)).sin() as f32;
            for _ in 0..channels {
                out.push(sample * 0.5);
            }
        }
        out
    }

    fn zero_crossings_hz(samples: &[f32], channels: usize, rate: u32) -> f64 {
        let mono: Vec<f32> = samples
            .chunks_exact(channels)
            .map(|frame| frame[0])
            .collect();
        let crossings = mono.windows(2).filter(|w| w[0] <= 0. && w[1] > 0.).count();
        crossings as f64 * f64::from(rate) / mono.len() as f64
    }

    #[test]
    fn clamp_and_audible_rate_bounds() {
        assert_eq!(clamp_rate(f64::NAN), 1.0);
        assert_eq!(clamp_rate(0.0), 1.0);
        assert_eq!(clamp_rate(-2.0), 1.0);
        assert_eq!(clamp_rate(0.1), MIN_RATE);
        assert_eq!(clamp_rate(8.0), MAX_RATE);
        assert_eq!(clamp_rate(1.5), 1.5);
        assert!(!audible_rate(0.25));
        assert!(audible_rate(0.5));
        assert!(audible_rate(1.5));
        assert!(audible_rate(2.0));
        assert!(!audible_rate(3.0));
    }

    #[test]
    fn wsola_preserves_pitch_across_review_speeds() {
        let rate = 48_000;
        let channels = 2;
        for speed in [0.5, 1.5, 2.0] {
            let mut stretch = Stretch::new(rate, channels);
            let input = sine(rate, 440.0, rate as usize * 2, usize::from(channels));
            stretch.push(&input, speed);
            let out = stretch.take(rate as usize / 2);
            assert_eq!(out.len(), (rate as usize / 2) * usize::from(channels));
            assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
            // Skip initial 10 ms transient and measure pitch via zero crossings.
            let body = &out[480 * usize::from(channels)..];
            let hz = zero_crossings_hz(body, usize::from(channels), rate);
            assert!(
                (hz - 440.0).abs() < 25.0,
                "speed {speed}: expected ~440 Hz, got {hz:.1} Hz"
            );
        }
    }

    #[test]
    fn nan_and_invalid_speeds_never_hang() {
        let rate = 48_000;
        let channels = 2;
        let input = sine(rate, 440.0, rate as usize / 2, usize::from(channels));
        for speed in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0, -2.0] {
            let mut stretch = Stretch::new(rate, channels);
            stretch.push(&input, speed);
            let out = stretch.take(1024);
            assert_eq!(out.len(), 1024 * usize::from(channels));
            assert!(out.iter().all(|s| s.is_finite()));
        }
    }
}
