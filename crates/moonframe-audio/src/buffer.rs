//! Editable multi-channel PCM buffer with revision-tracked dirty state,
//! undo/redo, peak envelope extraction and dBFS metering math.

use crate::wav::BitDepth;

/// Quietest level reported by the meter, in dBFS.
pub const FLOOR_DB: f32 = -60.0;
/// Default studio sample rate before any recording or file sets one.
pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;
/// Maximum undo history depth kept in memory.
const MAX_UNDO: usize = 32;
/// Maximum total `f32` samples across all channels in a single buffer
/// (64M samples = 256 MiB, ~11.6 min stereo or ~23 min mono at 48 kHz).
pub const MAX_BUFFER_SAMPLES: usize = 64 * 1024 * 1024;
/// Maximum total `f32` samples retained across both undo and redo stacks
/// (64M samples = 256 MiB), bounding total buffer + history memory to ~512 MiB.
pub const MAX_HISTORY_SAMPLES: usize = 64 * 1024 * 1024;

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

impl AudioSnapshot {
    fn sample_count(&self) -> usize {
        self.channels.iter().map(Vec::len).sum()
    }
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
    max_buffer_samples: usize,
    max_history_samples: usize,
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
            max_buffer_samples: MAX_BUFFER_SAMPLES,
            max_history_samples: MAX_HISTORY_SAMPLES,
        }
    }

    pub fn from_channels(channels: Vec<Vec<f32>>, sample_rate: u32, depth: BitDepth) -> Self {
        let mut normalized = normalize_channels(channels);
        let max_frames = MAX_BUFFER_SAMPLES / normalized.len().max(1);
        for channel in &mut normalized {
            channel.truncate(max_frames);
        }
        Self {
            channels: normalized,
            sample_rate: sample_rate.max(1),
            depth,
            revision: 0,
            next_revision: 1,
            saved_revision: Some(0),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_buffer_samples: MAX_BUFFER_SAMPLES,
            max_history_samples: MAX_HISTORY_SAMPLES,
        }
    }

    #[cfg(test)]
    pub(crate) fn set_limits(&mut self, max_buffer_samples: usize, max_history_samples: usize) {
        self.max_buffer_samples = max_buffer_samples;
        self.max_history_samples = max_history_samples;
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

    /// Total `f32` samples retained across both undo and redo stacks.
    pub fn history_sample_count(&self) -> usize {
        self.undo_stack
            .iter()
            .chain(&self.redo_stack)
            .map(AudioSnapshot::sample_count)
            .sum()
    }

    /// Maximum frames allowed for the current channel count within the sample budget.
    pub fn max_frames(&self) -> usize {
        self.max_buffer_samples / self.channel_count()
    }

    /// Remaining frame capacity before hitting the sample budget.
    pub fn remaining_frame_capacity(&self) -> usize {
        self.max_frames().saturating_sub(self.frames())
    }

    fn trim_history(&mut self, evict_undo_first: bool) {
        while self.history_sample_count() > self.max_history_samples {
            let removed = if evict_undo_first {
                if !self.undo_stack.is_empty() {
                    self.undo_stack.remove(0);
                    true
                } else if self.redo_stack.len() > 1 {
                    self.redo_stack.remove(0);
                    true
                } else {
                    false
                }
            } else if !self.redo_stack.is_empty() {
                self.redo_stack.remove(0);
                true
            } else if self.undo_stack.len() > 1 {
                self.undo_stack.remove(0);
                true
            } else {
                false
            };
            if !removed {
                self.undo_stack.clear();
                self.redo_stack.clear();
                break;
            }
        }
    }

    /// Pushes a previously captured [`AudioSnapshot`] onto the undo stack,
    /// evicting the oldest entries to stay within `MAX_UNDO` and the history sample budget.
    pub fn push_snapshot(&mut self, snapshot: AudioSnapshot) {
        self.redo_stack.clear();
        let incoming = snapshot.sample_count();
        if incoming > self.max_history_samples {
            self.undo_stack.clear();
            return;
        }
        while self.undo_stack.len() >= MAX_UNDO
            || self.history_sample_count().saturating_add(incoming) > self.max_history_samples
        {
            if self.undo_stack.is_empty() {
                break;
            }
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(snapshot);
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
        self.trim_history(true);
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
        self.trim_history(false);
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
        let max_frames = self.max_frames();
        let start = start_frame.min(self.frames()).min(max_frames);
        let avail = max_frames.saturating_sub(start);
        let len = incoming.first().map_or(0, Vec::len).min(avail);
        if len == 0 {
            return start;
        }
        let end = start + len;
        for (dest, src) in self.channels.iter_mut().zip(&incoming) {
            if dest.len() < end {
                dest.resize(end, 0.0);
            }
            dest[start..end].copy_from_slice(&src[..len]);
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
        let avail = self.remaining_frame_capacity();
        let len = incoming.first().map_or(0, Vec::len).min(avail);
        if len == 0 {
            return at_frame.min(self.frames());
        }
        let at = at_frame.min(self.frames());
        for (dest, src) in self.channels.iter_mut().zip(&incoming) {
            dest.splice(at..at, src[..len].iter().copied());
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
        let kept_after_remove = self.frames().saturating_sub(end - start);
        let avail = self.max_frames().saturating_sub(kept_after_remove);
        let inserted = incoming.first().map_or(0, Vec::len).min(avail);
        for (dest, src) in self.channels.iter_mut().zip(&incoming) {
            dest.splice(start..end, src[..inserted].iter().copied());
        }
        self.bump_revision();
        start + inserted
    }

    /// Applies one converted recording block at `cursor`, advancing `cursor` and
    /// returning `(written_frames, truncated_by_limit)`.
    pub(crate) fn append_recording_block(
        &mut self,
        replacing_selection: bool,
        cursor: &mut usize,
        block: &[Vec<f32>],
        target_rate: u32,
    ) -> (usize, bool) {
        let added = block.first().map_or(0, Vec::len);
        if added == 0 {
            return (0, false);
        }
        let prev = *cursor;
        let end = if replacing_selection {
            self.insert_at_raw(prev, block, target_rate)
        } else {
            self.overwrite_at_raw(prev, block, target_rate)
        };
        let written = end.saturating_sub(prev);
        *cursor = end;
        (written, written < added)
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

/// Stateful linear resampler preserving fractional sample phase and every
/// unconsumed input sample continuously across drained recording chunks.
#[derive(Clone, Debug)]
pub struct StreamResampler {
    from_rate: u32,
    to_rate: u32,
    step: f64,
    /// Fractional read cursor relative to `pending[ch][0]`; always >= 0.0.
    pos: f64,
    /// Unconsumed input tail retained across chunks (only samples at or after
    /// `floor(pos)` are kept).
    pending: Vec<Vec<f32>>,
    /// Total input frames fed so far.
    total_in: usize,
    /// Total output frames emitted so far.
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
            pending: Vec::new(),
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
        if self.pending.len() != ch_count {
            self.pending = vec![Vec::new(); ch_count];
        }
        for (dst, src) in self.pending.iter_mut().zip(chunk) {
            dst.extend_from_slice(src);
        }
        self.total_in += n;

        let max_total_out = ((self.total_in as f64) / self.step).floor() as usize;
        let avail = self.pending.first().map_or(0, Vec::len);
        let mut out = vec![Vec::new(); ch_count];

        while self.total_out < max_total_out {
            let idx = self.pos.floor() as usize;
            if idx + 1 >= avail {
                break;
            }
            let frac = (self.pos - idx as f64) as f32;
            for (dst, src) in out.iter_mut().zip(&self.pending) {
                let s0 = src[idx];
                let s1 = src[idx + 1];
                dst.push(s0 + (s1 - s0) * frac);
            }
            self.pos += self.step;
            self.total_out += 1;
        }

        // Discard only samples strictly before `floor(pos)`, keeping at least
        // the sample at `floor(pos)` (or the last sample) so `pos` never goes negative.
        let drop_count = (self.pos.floor() as usize).min(avail.saturating_sub(1));
        if drop_count > 0 {
            for ch in &mut self.pending {
                ch.drain(..drop_count);
            }
            self.pos -= drop_count as f64;
        }
        out
    }

    /// Emits any final boundary sample(s) owed at the end of the take so total
    /// length and values match continuous single-shot resampling.
    pub fn flush(&mut self) -> Vec<Vec<f32>> {
        if self.from_rate == self.to_rate || self.total_in == 0 || self.pending.is_empty() {
            self.pending.clear();
            return Vec::new();
        }
        let avail = self.pending.first().map_or(0, Vec::len);
        if avail == 0 {
            self.pending.clear();
            return Vec::new();
        }
        let target_total = ((self.total_in as f64) / self.step).floor() as usize;
        let remaining = target_total.saturating_sub(self.total_out);
        let mut out = vec![Vec::with_capacity(remaining); self.pending.len()];
        let last = avail - 1;
        while self.total_out < target_total {
            let raw_idx = self.pos.floor() as usize;
            let first = raw_idx.min(last);
            let next = (first + 1).min(last);
            let frac = (self.pos - raw_idx as f64) as f32;
            for (dst, src) in out.iter_mut().zip(&self.pending) {
                dst.push(src[first] + (src[next] - src[first]) * frac);
            }
            self.pos += self.step;
            self.total_out += 1;
        }
        self.pending.clear();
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
