//! Editable multi-channel PCM buffer with revision-tracked dirty state,
//! undo/redo, peak envelope extraction and dBFS metering math.

use crate::wav::BitDepth;

/// Quietest level reported by the meter, in dBFS.
pub const FLOOR_DB: f32 = -60.0;
/// Default studio sample rate before any recording or file sets one.
pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;
/// Maximum undo history depth kept in memory.
const MAX_UNDO: usize = 32;

/// Downsampled waveform envelope for one channel.
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelPeaks {
    pub name: String,
    pub min: Vec<f32>,
    pub max: Vec<f32>,
}

/// Snapshot of audio samples and revision (without undo history) for undo/redo.
#[derive(Clone, Debug)]
pub struct AudioSnapshot {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: u32,
    pub revision: u64,
}

/// A planar audio buffer (`channels[ch][frame]`, `-1.0..=1.0`) with undo/redo.
#[derive(Clone, Debug)]
pub struct AudioBuffer {
    pub channels: Vec<Vec<f32>>,
    pub sample_rate: u32,
    pub depth: BitDepth,
    revision: u64,
    next_revision: u64,
    saved_revision: Option<u64>,
    undo_stack: Vec<AudioSnapshot>,
    redo_stack: Vec<AudioSnapshot>,
}

impl Default for AudioBuffer {
    fn default() -> Self {
        Self::empty(DEFAULT_SAMPLE_RATE, 2)
    }
}

impl AudioBuffer {
    pub fn empty(sample_rate: u32, channel_count: usize) -> Self {
        let count = channel_count.clamp(1, 2);
        Self {
            channels: vec![Vec::new(); count],
            sample_rate: sample_rate.max(1),
            depth: BitDepth::default(),
            revision: 0,
            next_revision: 1,
            saved_revision: Some(0),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn from_channels(channels: Vec<Vec<f32>>, sample_rate: u32, depth: BitDepth) -> Self {
        let normalized = normalize_channels(channels);
        Self {
            channels: normalized,
            sample_rate: sample_rate.max(1),
            depth,
            revision: 0,
            next_revision: 1,
            saved_revision: Some(0),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    /// Whether the buffer differs from the last saved or opened revision.
    pub fn is_edited(&self) -> bool {
        self.saved_revision != Some(self.revision)
    }

    /// Marks the current buffer revision as saved on disk.
    pub fn mark_saved(&mut self) {
        self.saved_revision = Some(self.revision);
    }

    /// Current content revision (changes on every sample edit, undo, or redo).
    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn bump_revision(&mut self) {
        self.revision = self.next_revision;
        self.next_revision = self.next_revision.saturating_add(1);
    }

    /// Captures only the sample payload and revision (never cloning undo/redo).
    pub fn snapshot(&self) -> AudioSnapshot {
        AudioSnapshot {
            channels: self.channels.clone(),
            sample_rate: self.sample_rate,
            revision: self.revision,
        }
    }

    /// Restores raw samples and revision without pushing an undo entry.
    pub fn restore_snapshot(&mut self, snapshot: AudioSnapshot) {
        self.channels = snapshot.channels;
        self.sample_rate = snapshot.sample_rate;
        self.revision = snapshot.revision;
    }

    /// Pushes a previously captured [`AudioSnapshot`] onto the undo stack.
    pub fn push_snapshot(&mut self, snapshot: AudioSnapshot) {
        if self.undo_stack.len() >= MAX_UNDO {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(snapshot);
        self.redo_stack.clear();
    }

    pub fn channel_count(&self) -> usize {
        self.channels.len().max(1)
    }

    pub fn frames(&self) -> usize {
        self.channels.first().map_or(0, Vec::len)
    }

    pub fn duration(&self) -> f64 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        self.frames() as f64 / f64::from(self.sample_rate)
    }

    pub fn frame_at(&self, seconds: f64) -> usize {
        if seconds <= 0.0 || self.sample_rate == 0 {
            return 0;
        }
        let raw = (seconds * f64::from(self.sample_rate)).round() as usize;
        raw.min(self.frames())
    }

    pub fn seconds_at(&self, frame: usize) -> f64 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        frame as f64 / f64::from(self.sample_rate)
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Saves the current buffer onto the undo stack.
    pub fn push_undo(&mut self) {
        let snap = self.snapshot();
        self.push_snapshot(snap);
    }

    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(AudioSnapshot {
            channels: std::mem::replace(&mut self.channels, prev.channels),
            sample_rate: std::mem::replace(&mut self.sample_rate, prev.sample_rate),
            revision: std::mem::replace(&mut self.revision, prev.revision),
        });
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(AudioSnapshot {
            channels: std::mem::replace(&mut self.channels, next.channels),
            sample_rate: std::mem::replace(&mut self.sample_rate, next.sample_rate),
            revision: std::mem::replace(&mut self.revision, next.revision),
        });
        true
    }

    /// Ensures the buffer has `target` channels (duplicating mono to stereo or
    /// downmixing stereo to mono only when needed).
    fn match_channels(&mut self, incoming: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let incoming = normalize_channels(incoming.to_vec());
        if self.frames() == 0 {
            self.channels = vec![Vec::new(); incoming.len()];
            return incoming;
        }
        let target = self.channels.len();
        if incoming.len() == target {
            return incoming;
        }
        if incoming.len() == 1 && target == 2 {
            return vec![incoming[0].clone(), incoming[0].clone()];
        }
        if incoming.len() == 2 && target == 1 {
            let mixed: Vec<f32> = incoming[0]
                .iter()
                .zip(&incoming[1])
                .map(|(l, r)| (l + r) * 0.5)
                .collect();
            return vec![mixed];
        }
        incoming
    }

    /// Overwrites frames starting at `start_frame` with samples already at
    /// `self.sample_rate` (or adopting `incoming_rate` when the buffer is empty).
    pub fn overwrite_at_raw(
        &mut self,
        start_frame: usize,
        recorded: &[Vec<f32>],
        incoming_rate: u32,
    ) -> usize {
        if self.frames() == 0 && incoming_rate > 0 {
            self.sample_rate = incoming_rate;
        }
        let incoming = self.match_channels(recorded);
        let len = incoming.first().map_or(0, Vec::len);
        if len == 0 {
            return start_frame;
        }
        let start = start_frame.min(self.frames());
        let end = start + len;
        for (dest, src) in self.channels.iter_mut().zip(&incoming) {
            if dest.len() < end {
                dest.resize(end, 0.0);
            }
            dest[start..end].copy_from_slice(src);
        }
        self.bump_revision();
        end
    }

    /// Overwrites frames starting at `start_frame` (Audition-style punch-in
    /// without a selection). Extends the buffer if recording goes past the end.
    pub fn overwrite_at(
        &mut self,
        start_frame: usize,
        recorded: &[Vec<f32>],
        recorded_rate: u32,
    ) -> usize {
        let recorded = resample_channels(recorded, recorded_rate, self.target_rate(recorded_rate));
        self.overwrite_at_raw(start_frame, &recorded, recorded_rate)
    }

    /// Inserts frames at `at_frame` with samples already at `self.sample_rate`.
    pub fn insert_at_raw(
        &mut self,
        at_frame: usize,
        recorded: &[Vec<f32>],
        incoming_rate: u32,
    ) -> usize {
        if self.frames() == 0 && incoming_rate > 0 {
            self.sample_rate = incoming_rate;
        }
        let incoming = self.match_channels(recorded);
        let len = incoming.first().map_or(0, Vec::len);
        if len == 0 {
            return at_frame;
        }
        let at = at_frame.min(self.frames());
        for (dest, src) in self.channels.iter_mut().zip(&incoming) {
            dest.splice(at..at, src.iter().copied());
        }
        self.bump_revision();
        at + len
    }

    /// Inserts frames at `at_frame` without overwriting what follows (used for
    /// incremental live punch-in over a previously removed selection).
    pub fn insert_at(
        &mut self,
        at_frame: usize,
        recorded: &[Vec<f32>],
        recorded_rate: u32,
    ) -> usize {
        let recorded = resample_channels(recorded, recorded_rate, self.target_rate(recorded_rate));
        self.insert_at_raw(at_frame, &recorded, recorded_rate)
    }

    /// Replaces `[start_frame, end_frame)` with `recorded` (Audition-style
    /// punch-in over a selected range).
    pub fn replace_range(
        &mut self,
        start_frame: usize,
        end_frame: usize,
        recorded: &[Vec<f32>],
        recorded_rate: u32,
    ) -> usize {
        let recorded = resample_channels(recorded, recorded_rate, self.target_rate(recorded_rate));
        if self.frames() == 0 && recorded_rate > 0 {
            self.sample_rate = recorded_rate;
        }
        let incoming = self.match_channels(&recorded);
        let start = start_frame.min(self.frames());
        let end = end_frame.min(self.frames()).max(start);
        let inserted = incoming.first().map_or(0, Vec::len);
        for (dest, src) in self.channels.iter_mut().zip(&incoming) {
            dest.splice(start..end, src.iter().copied());
        }
        self.bump_revision();
        start + inserted
    }

    /// Removes `[start_frame, end_frame)` without pushing an undo snapshot.
    pub(crate) fn drain_range_raw(&mut self, start_frame: usize, end_frame: usize) {
        let start = start_frame.min(self.frames());
        let end = end_frame.min(self.frames());
        if end > start {
            for channel in &mut self.channels {
                channel.drain(start..end);
            }
            self.bump_revision();
        }
    }

    /// Deletes `[start_frame, end_frame)` from all channels.
    pub fn delete_range(&mut self, start_frame: usize, end_frame: usize) -> bool {
        let start = start_frame.min(self.frames());
        let end = end_frame.min(self.frames());
        if end <= start {
            return false;
        }
        self.push_undo();
        self.drain_range_raw(start, end);
        true
    }

    /// Keeps only `[start_frame, end_frame)` in all channels.
    pub fn crop_range(&mut self, start_frame: usize, end_frame: usize) -> bool {
        let start = start_frame.min(self.frames());
        let end = end_frame.min(self.frames());
        if end <= start || (start == 0 && end == self.frames()) {
            return false;
        }
        self.push_undo();
        for channel in &mut self.channels {
            *channel = channel[start..end].to_vec();
        }
        self.bump_revision();
        true
    }

    pub fn clear(&mut self) -> bool {
        if self.frames() == 0 {
            return false;
        }
        self.push_undo();
        for channel in &mut self.channels {
            channel.clear();
        }
        self.bump_revision();
        true
    }

    fn target_rate(&self, recorded_rate: u32) -> u32 {
        if self.frames() == 0 && recorded_rate > 0 {
            recorded_rate
        } else {
            self.sample_rate
        }
    }

    /// Computes downsampled min/max peak envelopes for `[start_frac, end_frac]`
    /// of the buffer, suitable for `waveform-editor`.
    pub fn peaks(&self, start_frac: f64, end_frac: f64, buckets: usize) -> Vec<ChannelPeaks> {
        let total = self.frames();
        let count = buckets.clamp(2, 600);
        let s_frac = start_frac.clamp(0.0, 1.0);
        let e_frac = end_frac.clamp(s_frac, 1.0);
        let start = (s_frac * total as f64).floor() as usize;
        let end = (e_frac * total as f64).ceil() as usize;
        let end = end.min(total);
        let span = end.saturating_sub(start);

        self.channels
            .iter()
            .enumerate()
            .map(|(idx, samples)| {
                let name = channel_name(idx, self.channels.len());
                if span == 0 {
                    return ChannelPeaks {
                        name,
                        min: Vec::new(),
                        max: Vec::new(),
                    };
                }
                let mut min = Vec::with_capacity(count);
                let mut max = Vec::with_capacity(count);
                for bucket in 0..count {
                    let b_start = start + (bucket * span) / count;
                    let b_end = (start + ((bucket + 1) * span) / count)
                        .max(b_start + 1)
                        .min(end);
                    let mut lo = 0.0f32;
                    let mut hi = 0.0f32;
                    for &sample in &samples[b_start..b_end] {
                        let clamped = sample.clamp(-1.0, 1.0);
                        if clamped < lo {
                            lo = clamped;
                        }
                        if clamped > hi {
                            hi = clamped;
                        }
                    }
                    min.push(round3(lo));
                    max.push(round3(hi));
                }
                ChannelPeaks { name, min, max }
            })
            .collect()
    }
}

pub fn channel_name(index: usize, total: usize) -> String {
    match (total, index) {
        (1, 0) => "Mono".into(),
        (2, 0) => "L".into(),
        (2, 1) => "R".into(),
        _ => format!("Ch {}", index + 1),
    }
}

/// Computes the RMS level in dBFS (`FLOOR_DB..=0.0`) of a sample slice.
pub fn level_db(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return FLOOR_DB;
    }
    let power = samples
        .iter()
        .map(|&s| {
            let s = if s.is_finite() {
                s
            } else {
                0.0
            };
            s * s
        })
        .sum::<f32>()
        / samples.len() as f32;
    if power <= 1e-12 {
        return FLOOR_DB;
    }
    (10.0 * power.log10()).clamp(FLOOR_DB, 0.0)
}

/// Computes the peak level in dBFS (`FLOOR_DB..=0.0`) of a sample slice.
pub fn peak_db(samples: &[f32]) -> f32 {
    let mut peak = 0.0f32;
    for &s in samples {
        let a = if s.is_finite() {
            s.abs()
        } else {
            0.0
        };
        if a > peak {
            peak = a;
        }
    }
    if peak <= 1e-6 {
        return FLOOR_DB;
    }
    (20.0 * peak.log10()).clamp(FLOOR_DB, 0.0)
}

/// Stateful linear resampler preserving fractional sample phase and boundary
/// samples continuously across drained recording chunks.
#[derive(Clone, Debug)]
pub struct StreamResampler {
    from_rate: u32,
    to_rate: u32,
    step: f64,
    /// Fractional read cursor relative to the start of the active window:
    /// index `0` is `prev` once initialized, and indices `1..=chunk_len` are
    /// the current chunk's samples.
    pos: f64,
    /// Last input sample per channel from the preceding chunk.
    prev: Option<Vec<f32>>,
    /// Total input frames fed so far, used on [`Self::flush`] to emit any
    /// remaining tail sample matching continuous resampling.
    total_in: usize,
    total_out: usize,
}

impl StreamResampler {
    pub fn new(from_rate: u32, to_rate: u32) -> Self {
        let from = from_rate.max(1);
        let to = to_rate.max(1);
        Self {
            from_rate: from,
            to_rate: to,
            step: f64::from(from) / f64::from(to),
            pos: 0.0,
            prev: None,
            total_in: 0,
            total_out: 0,
        }
    }

    pub fn push(&mut self, chunk: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let n = chunk.first().map_or(0, Vec::len);
        if n == 0 {
            return vec![Vec::new(); chunk.len()];
        }
        if self.from_rate == self.to_rate {
            self.total_in += n;
            self.total_out += n;
            return chunk.to_vec();
        }

        let ch_count = chunk.len();
        let mut out = vec![Vec::new(); ch_count];
        let next_total_in = self.total_in + n;
        let max_total_out = ((next_total_in as f64) / self.step).floor() as usize;

        if let Some(prev) = &self.prev {
            // Window has `n + 1` samples: index 0 is `prev`, indices 1..=n are `chunk`.
            let limit = n as f64;
            while self.pos < limit && self.total_out < max_total_out {
                let idx = self.pos.floor() as usize;
                let frac = (self.pos - idx as f64) as f32;
                for ch in 0..ch_count {
                    let s0 = if idx == 0 {
                        prev.get(ch).copied().unwrap_or(0.0)
                    } else {
                        chunk[ch][idx - 1]
                    };
                    let s1 = chunk[ch][idx];
                    out[ch].push(s0 + (s1 - s0) * frac);
                }
                self.pos += self.step;
                self.total_out += 1;
            }
            self.pos -= limit;
        } else {
            // First chunk: window has `n` samples `0..n`, last index is `n - 1`.
            let limit = (n - 1) as f64;
            while self.pos < limit && self.total_out < max_total_out {
                let idx = self.pos.floor() as usize;
                let frac = (self.pos - idx as f64) as f32;
                for ch in 0..ch_count {
                    let s0 = chunk[ch][idx];
                    let s1 = chunk[ch][idx + 1];
                    out[ch].push(s0 + (s1 - s0) * frac);
                }
                self.pos += self.step;
                self.total_out += 1;
            }
            self.pos -= limit;
        }

        let last: Vec<f32> = chunk.iter().map(|c| c[n - 1]).collect();
        self.prev = Some(last);
        self.total_in = next_total_in;
        out
    }

    /// Emits any final boundary sample(s) owed at the end of the take so total
    /// length matches continuous single-shot resampling.
    pub fn flush(&mut self) -> Vec<Vec<f32>> {
        if self.from_rate == self.to_rate || self.total_in == 0 {
            return Vec::new();
        }
        let Some(prev) = self.prev.take() else {
            return Vec::new();
        };
        let target_total = ((self.total_in as f64) / self.step).floor() as usize;
        let remaining = target_total.saturating_sub(self.total_out);
        if remaining == 0 {
            return vec![Vec::new(); prev.len()];
        }
        let mut out = vec![Vec::with_capacity(remaining); prev.len()];
        for _ in 0..remaining {
            for (dst, &sample) in out.iter_mut().zip(&prev) {
                dst.push(sample);
            }
            self.total_out += 1;
        }
        out
    }
}

pub fn resample_channels(channels: &[Vec<f32>], from: u32, to: u32) -> Vec<Vec<f32>> {
    if from == to || from == 0 || to == 0 {
        return channels.to_vec();
    }
    channels
        .iter()
        .map(|samples| resample_linear(samples, from, to))
        .collect()
}

fn resample_linear(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    if samples.is_empty() || from == to || from == 0 || to == 0 {
        return samples.to_vec();
    }
    let step = f64::from(from) / f64::from(to);
    let len = ((samples.len() as f64) / step).floor() as usize;
    let last = samples.len() - 1;
    (0..len)
        .map(|idx| {
            let pos = idx as f64 * step;
            let first = (pos as usize).min(last);
            let next = (first + 1).min(last);
            let frac = (pos - first as f64) as f32;
            samples[first] + (samples[next] - samples[first]) * frac
        })
        .collect()
}

fn normalize_channels(mut channels: Vec<Vec<f32>>) -> Vec<Vec<f32>> {
    if channels.is_empty() {
        return vec![Vec::new(), Vec::new()];
    }
    channels.truncate(2);
    let len = channels.iter().map(Vec::len).min().unwrap_or(0);
    for channel in &mut channels {
        channel.truncate(len);
    }
    channels
}

fn round3(value: f32) -> f32 {
    (value * 1000.0).round() / 1000.0
}
