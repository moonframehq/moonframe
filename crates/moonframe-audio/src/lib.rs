//! The `audio` native provider: full-quality studio audio recording, playback,
//! waveform peak envelopes, stereo dBFS metering, non-destructive undoable
//! editing (punch-in, crop, delete) and lossless 16/24/32-bit float WAV I/O.
//!
//! Security boundary:
//! - Every message requires the sender mod to be listed in `[settings] recorders`
//!   of `providers/audio/provider.toml`.
//! - Public `app.audio` carries only `{ available, state, owner? }`. Waveform
//!   peaks, live dBFS meters, device names and document names are sent solely
//!   to the active authorized recorder mod as `{ event = "audio", ... }`.
//! - `open` and `save` are confined to canonicalized `[settings] folders`,
//!   require a `.wav` extension, refuse symlinks, and never leak host paths.

// keep-sorted start
mod buffer;
mod device;
mod files;
mod wav;
// keep-sorted end

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod bench;
#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

pub use {
    buffer::{
        AudioBuffer, AudioSnapshot, ChannelPeaks, DEFAULT_SAMPLE_RATE, FLOOR_DB,
        MAX_BUFFER_SAMPLES, MAX_HISTORY_SAMPLES, StreamResampler, level_db, peak_db,
    },
    device::{AudioBackend, CaptureStream, DeviceInfo, PlaybackStream, SystemBackend},
    wav::{BitDepth, DecodedWav, decode as decode_wav, encode as encode_wav},
};

use {
    buffer::channel_name,
    files::{MAX_WAV_OPEN_BYTES, OPEN_FAILED, open_wav, prepare_save, read_allowed_folders},
    moonframe_core::Data,
    moonframe_providers::{Handle, Mods, Native, from_json, owner, to_json},
    serde_json::{Value, json},
    std::{
        path::PathBuf,
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::{Duration, Instant},
    },
};

/// Number of min/max buckets sent for the zoomed main waveform viewport.
const WAVEFORM_BUCKETS: usize = 240;
/// Number of min/max buckets sent for the top overview minimap strip.
const OVERVIEW_BUCKETS: usize = 160;
/// Minimum visible viewport fraction when zoomed in (1% of the recording).
const MIN_VIEW_SPAN: f64 = 0.01;
/// Peak hold time before decay begins.
const PEAK_HOLD: Duration = Duration::from_millis(900);
/// Peak decay rate in dB per second after [`PEAK_HOLD`].
const PEAK_DECAY_DB_PER_SEC: f32 = 24.0;

/// Constructs the native `audio` provider backed by the host's audio devices.
pub fn native() -> Box<dyn Native> {
    Box::new(AudioProvider::new(Arc::new(SystemBackend)))
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct RangeSec {
    start: f64,
    end: f64,
}

#[derive(Clone, Copy, Debug)]
struct MeterTrack {
    level: f32,
    peak: f32,
    peak_at: Instant,
}

impl Default for MeterTrack {
    fn default() -> Self {
        Self {
            level: FLOOR_DB,
            peak: FLOOR_DB,
            peak_at: Instant::now(),
        }
    }
}

enum Phase {
    Idle,
    Recording {
        stream: Box<dyn CaptureStream>,
        /// Sample-only snapshot captured before recording (no undo/redo stack),
        /// committed as one undo step when recording finishes.
        base: AudioSnapshot,
        /// Stateful resampler preserving fractional phase and boundary samples
        /// continuously across drained chunks until `stop()`.
        resampler: StreamResampler,
        target_rate: u32,
        /// Start frame of this recording / punch-in.
        start_frame: usize,
        /// Next frame index where incoming drained samples are written.
        cursor_frame: usize,
        /// True when recording over a removed selection (insert incrementally);
        /// false when overwriting from playhead onward.
        replacing_selection: bool,
        /// Whether at least one frame has been captured during this take.
        has_captured: bool,
    },
    Playing {
        stream: Box<dyn PlaybackStream>,
        /// Where playback started, so stopping returns the playhead there.
        origin_frame: usize,
    },
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct AudioProvider {
    backend: Arc<dyn AudioBackend>,
    recorders: Mods,
    allowed_folders: Vec<PathBuf>,
    session_owner: Option<String>,
    buffer: AudioBuffer,
    playhead_frame: usize,
    selection: Option<(usize, usize)>,
    recording_range: Option<RangeSec>,
    looping: bool,
    view_start: f64,
    view_end: f64,
    input_device: Option<String>,
    inputs: Arc<Mutex<Option<Vec<DeviceInfo>>>>,
    cached_inputs: Vec<DeviceInfo>,
    refreshing_devices: Arc<AtomicBool>,
    file_path: Option<PathBuf>,
    error: Option<String>,
    meters: Vec<MeterTrack>,
    last_meter_tick: Instant,
    phase: Phase,
    document_id: u64,
    cached_overview: Option<(u64, u64, Vec<Value>)>,
    cached_waveform: Option<(u64, u64, u64, u64, Vec<Value>)>,
    last_public: Option<Value>,
    dirty_publish: bool,
}

impl AudioProvider {
    pub fn new(backend: Arc<dyn AudioBackend>) -> Self {
        Self {
            backend,
            recorders: Mods::default(),
            allowed_folders: Vec::new(),
            session_owner: None,
            buffer: AudioBuffer::default(),
            playhead_frame: 0,
            selection: None,
            recording_range: None,
            looping: false,
            view_start: 0.0,
            view_end: 1.0,
            input_device: None,
            inputs: Arc::new(Mutex::new(None)),
            cached_inputs: Vec::new(),
            refreshing_devices: Arc::new(AtomicBool::new(false)),
            file_path: None,
            error: None,
            meters: vec![MeterTrack::default(); 2],
            last_meter_tick: Instant::now(),
            phase: Phase::Idle,
            document_id: 0,
            cached_overview: None,
            cached_waveform: None,
            last_public: None,
            dirty_publish: true,
        }
    }

    fn refresh_devices(&self) {
        if self
            .refreshing_devices
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let backend = Arc::clone(&self.backend);
        let target = Arc::clone(&self.inputs);
        let flag = Arc::clone(&self.refreshing_devices);
        let spawned = thread::Builder::new()
            .name("audio-devices".into())
            .spawn(move || {
                struct Reset(Arc<AtomicBool>);
                impl Drop for Reset {
                    fn drop(&mut self) {
                        self.0.store(false, Ordering::Release);
                    }
                }
                let _reset = Reset(flag);
                let found = backend.list_inputs();
                *lock(&target) = Some(found);
            });
        if spawned.is_err() {
            self.refreshing_devices.store(false, Ordering::Release);
        }
    }

    fn sync_devices(&mut self) -> bool {
        let incoming = lock(&self.inputs).take();
        if let Some(devices) = incoming {
            self.cached_inputs = devices;
            return true;
        }
        false
    }

    fn update_meters(&mut self, levels: &[f32]) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_meter_tick).as_secs_f32();
        self.last_meter_tick = now;
        let count = levels.len().max(self.buffer.channel_count()).clamp(1, 2);
        if self.meters.len() != count {
            self.meters = vec![MeterTrack::default(); count];
        }
        for (idx, meter) in self.meters.iter_mut().enumerate() {
            let level = levels
                .get(idx)
                .copied()
                .unwrap_or(FLOOR_DB)
                .clamp(FLOOR_DB, 0.0);
            meter.level = level;
            if level >= meter.peak {
                meter.peak = level;
                meter.peak_at = now;
            } else if now.duration_since(meter.peak_at) > PEAK_HOLD {
                meter.peak = (meter.peak - PEAK_DECAY_DB_PER_SEC * dt)
                    .max(level)
                    .max(FLOOR_DB);
            }
        }
    }

    fn reset_meters(&mut self) {
        let count = self.buffer.channel_count().clamp(1, 2);
        self.meters = vec![MeterTrack::default(); count];
    }

    fn start_recording(&mut self) -> Result<(), String> {
        self.stop_active(false);
        self.error = None;
        let stream = self.backend.start_record(self.input_device.as_deref())?;
        let input_rate = stream.sample_rate().max(1);
        let base = self.buffer.snapshot();
        let (start_frame, replacing_selection) = match self.selection {
            Some((s, e)) if e > s => {
                let s = s.min(self.buffer.frames());
                let e = e.min(self.buffer.frames());
                self.buffer.drain_range_raw(s, e);
                (s, true)
            },
            _ => (self.playhead_frame.min(self.buffer.frames()), false),
        };
        let target_rate = if self.buffer.frames() == 0 {
            input_rate
        } else {
            self.buffer.sample_rate
        };
        let start_sec = self.buffer.seconds_at(start_frame);
        self.recording_range = Some(RangeSec {
            start: start_sec,
            end: start_sec,
        });
        self.playhead_frame = start_frame;
        self.phase = Phase::Recording {
            stream,
            base,
            resampler: StreamResampler::new(input_rate, target_rate),
            target_rate,
            start_frame,
            cursor_frame: start_frame,
            replacing_selection,
            has_captured: false,
        };
        self.last_meter_tick = Instant::now();
        self.dirty_publish = true;
        Ok(())
    }

    fn start_playback(&mut self) -> Result<(), String> {
        if self.buffer.frames() == 0 {
            return Err("Nothing recorded to play".into());
        }
        self.stop_active(false);
        self.error = None;
        let origin_frame = match self.selection {
            Some((s, e)) if e > s => s.min(self.buffer.frames()),
            _ => {
                if self.playhead_frame >= self.buffer.frames() {
                    0
                } else {
                    self.playhead_frame
                }
            },
        };
        let end_frame = match self.selection {
            Some((_, e)) if e > origin_frame => e.min(self.buffer.frames()),
            _ => self.buffer.frames(),
        };
        let stream = self.backend.start_play(
            self.buffer.channels.clone(),
            self.buffer.sample_rate,
            origin_frame,
            end_frame,
            self.looping,
        )?;
        self.playhead_frame = origin_frame;
        self.phase = Phase::Playing {
            stream,
            origin_frame,
        };
        self.last_meter_tick = Instant::now();
        self.dirty_publish = true;
        Ok(())
    }

    fn stop_active(&mut self, return_playhead: bool) {
        let previous = std::mem::replace(&mut self.phase, Phase::Idle);
        match previous {
            Phase::Idle => {},
            Phase::Recording {
                stream,
                base,
                mut resampler,
                target_rate,
                start_frame,
                mut cursor_frame,
                replacing_selection,
                mut has_captured,
            } => {
                let tail = stream.stop();
                for block in [resampler.push(&tail), resampler.flush()] {
                    if block.first().is_some_and(|ch| !ch.is_empty()) {
                        cursor_frame = if replacing_selection {
                            self.buffer.insert_at_raw(cursor_frame, &block, target_rate)
                        } else {
                            self.buffer
                                .overwrite_at_raw(cursor_frame, &block, target_rate)
                        };
                        has_captured = true;
                    }
                }
                if has_captured {
                    self.buffer.push_snapshot(base);
                    self.playhead_frame = cursor_frame.min(self.buffer.frames());
                    self.selection = None;
                } else {
                    self.buffer.restore_snapshot(base);
                    self.playhead_frame = start_frame.min(self.buffer.frames());
                }
                self.recording_range = None;
                self.reset_meters();
                self.dirty_publish = true;
            },
            Phase::Playing {
                stream,
                origin_frame,
            } => {
                let current = stream.playhead_frame();
                stream.stop();
                self.playhead_frame = if return_playhead {
                    origin_frame.min(self.buffer.frames())
                } else {
                    current.min(self.buffer.frames())
                };
                self.reset_meters();
                self.dirty_publish = true;
            },
        }
    }

    fn poll_active(&mut self) {
        match &mut self.phase {
            Phase::Idle => {},
            Phase::Recording {
                stream,
                resampler,
                target_rate,
                start_frame,
                cursor_frame,
                replacing_selection,
                has_captured,
                ..
            } => {
                if let Some(problem) = stream.problem() {
                    self.error = Some(problem);
                    self.stop_active(false);
                    return;
                }
                let levels = stream.levels();
                let chunk = stream.drain();
                let converted = resampler.push(&chunk);
                let added = converted.first().map_or(0, Vec::len);
                if added > 0 {
                    let prev_cursor = *cursor_frame;
                    let end_frame = if *replacing_selection {
                        self.buffer
                            .insert_at_raw(prev_cursor, &converted, *target_rate)
                    } else {
                        self.buffer
                            .overwrite_at_raw(prev_cursor, &converted, *target_rate)
                    };
                    let written = end_frame.saturating_sub(prev_cursor);
                    if written > 0 {
                        *cursor_frame = end_frame;
                        *has_captured = true;
                        self.playhead_frame = end_frame.min(self.buffer.frames());
                        self.recording_range = Some(RangeSec {
                            start: self.buffer.seconds_at(*start_frame),
                            end: self.buffer.seconds_at(end_frame),
                        });
                    }
                    if written < added {
                        self.error = Some("Recording reached maximum length".into());
                        self.stop_active(false);
                        return;
                    }
                }
                self.update_meters(&levels);
                self.dirty_publish = true;
            },
            Phase::Playing { stream, .. } => {
                if let Some(problem) = stream.problem() {
                    self.error = Some(problem);
                    self.stop_active(true);
                    return;
                }
                if stream.finished() {
                    self.stop_active(true);
                    return;
                }
                let frame = stream.playhead_frame();
                let levels = stream.levels();
                self.playhead_frame = frame.min(self.buffer.frames());
                self.update_meters(&levels);
                self.dirty_publish = true;
            },
        }
    }

    fn handle_action(&mut self, action: &str, payload: &Value) -> Result<(), String> {
        match action {
            "subscribe" => {
                self.dirty_publish = true;
                Ok(())
            },
            "record" => self.start_recording(),
            "toggle-record" => {
                if matches!(self.phase, Phase::Recording { .. }) {
                    self.stop_active(false);
                    Ok(())
                } else {
                    self.start_recording()
                }
            },
            "stop" => {
                self.stop_active(true);
                Ok(())
            },
            "pause" => {
                self.stop_active(false);
                Ok(())
            },
            "play" => self.start_playback(),
            "toggle-play" => {
                if matches!(self.phase, Phase::Playing { .. }) {
                    self.stop_active(true);
                    Ok(())
                } else {
                    self.start_playback()
                }
            },
            "return-to-start" => {
                self.stop_active(false);
                self.playhead_frame = 0;
                self.dirty_publish = true;
                Ok(())
            },
            "seek" => {
                let seconds = payload
                    .get("seconds")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);
                let clear = payload
                    .get("clear_selection")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let was_playing = matches!(self.phase, Phase::Playing { .. });
                if was_playing {
                    self.stop_active(false);
                }
                self.playhead_frame = self.buffer.frame_at(seconds);
                if clear {
                    self.selection = None;
                }
                self.dirty_publish = true;
                if was_playing {
                    self.start_playback()?;
                }
                Ok(())
            },
            "select" => {
                let start = payload.get("start").and_then(Value::as_f64).unwrap_or(0.0);
                let end = payload.get("end").and_then(Value::as_f64).unwrap_or(start);
                let (lo, hi) = if start <= end {
                    (start, end)
                } else {
                    (end, start)
                };
                let s_frame = self.buffer.frame_at(lo);
                let e_frame = self.buffer.frame_at(hi);
                if e_frame > s_frame {
                    self.selection = Some((s_frame, e_frame));
                    self.playhead_frame = s_frame;
                } else {
                    self.selection = None;
                    self.playhead_frame = s_frame;
                }
                self.dirty_publish = true;
                Ok(())
            },
            "clear-selection" => {
                self.selection = None;
                self.dirty_publish = true;
                Ok(())
            },
            "set-view" => {
                let start = payload.get("start").and_then(Value::as_f64).unwrap_or(0.0);
                let end = payload.get("end").and_then(Value::as_f64).unwrap_or(1.0);
                self.set_view(start, end);
                Ok(())
            },
            "zoom-in" => {
                let anchor = payload.get("anchor").and_then(Value::as_f64);
                self.zoom(0.5, anchor);
                Ok(())
            },
            "zoom-out" => {
                let anchor = payload.get("anchor").and_then(Value::as_f64);
                self.zoom(2.0, anchor);
                Ok(())
            },
            "zoom" => {
                let factor = payload
                    .get("factor")
                    .and_then(Value::as_f64)
                    .unwrap_or(1.0)
                    .clamp(0.1, 10.0);
                let anchor = payload.get("anchor").and_then(Value::as_f64);
                self.zoom(factor, anchor);
                Ok(())
            },
            "zoom-fit" => {
                self.view_start = 0.0;
                self.view_end = 1.0;
                self.dirty_publish = true;
                Ok(())
            },
            "toggle-loop" => {
                self.looping = !self.looping;
                if let Phase::Playing { stream, .. } = &self.phase {
                    stream.set_looping(self.looping);
                }
                self.dirty_publish = true;
                Ok(())
            },
            "set-loop" => {
                if let Some(enabled) = payload.get("enabled").and_then(Value::as_bool) {
                    self.looping = enabled;
                    if let Phase::Playing { stream, .. } = &self.phase {
                        stream.set_looping(enabled);
                    }
                    self.dirty_publish = true;
                }
                Ok(())
            },
            "set-input" => {
                let id = payload
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|value| !value.is_empty() && *value != "default")
                    .map(str::to_owned);
                self.input_device = id;
                self.dirty_publish = true;
                Ok(())
            },
            "set-bit-depth" => {
                let raw = payload
                    .get("depth")
                    .and_then(Value::as_str)
                    .ok_or("Missing `depth` (16-bit, 24-bit, or 32-bit float)")?;
                let depth =
                    BitDepth::parse(raw).ok_or_else(|| format!("Unknown bit depth `{raw}`"))?;
                self.buffer.depth = depth;
                self.dirty_publish = true;
                Ok(())
            },
            "crop" => {
                self.stop_active(false);
                let Some((s, e)) = self.selection else {
                    return Err("Select a range to crop".into());
                };
                if self.buffer.crop_range(s, e) {
                    self.selection = None;
                    self.playhead_frame = 0;
                    self.view_start = 0.0;
                    self.view_end = 1.0;
                    self.dirty_publish = true;
                }
                Ok(())
            },
            "delete" => {
                self.stop_active(false);
                let Some((s, e)) = self.selection else {
                    return Err("Select a range to delete".into());
                };
                if self.buffer.delete_range(s, e) {
                    self.selection = None;
                    self.playhead_frame = s.min(self.buffer.frames());
                    self.dirty_publish = true;
                }
                Ok(())
            },
            "undo" => {
                self.stop_active(false);
                if self.buffer.undo() {
                    self.selection = None;
                    self.playhead_frame = self.playhead_frame.min(self.buffer.frames());
                    self.dirty_publish = true;
                }
                Ok(())
            },
            "redo" => {
                self.stop_active(false);
                if self.buffer.redo() {
                    self.selection = None;
                    self.playhead_frame = self.playhead_frame.min(self.buffer.frames());
                    self.dirty_publish = true;
                }
                Ok(())
            },
            "clear" => {
                self.stop_active(false);
                if self.buffer.clear() {
                    self.selection = None;
                    self.playhead_frame = 0;
                    self.view_start = 0.0;
                    self.view_end = 1.0;
                    self.dirty_publish = true;
                }
                Ok(())
            },
            "open" => {
                self.stop_active(false);
                let raw = payload
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or(OPEN_FAILED)?;
                let (path, bytes) = open_wav(raw, &self.allowed_folders, MAX_WAV_OPEN_BYTES)?;
                let decoded = wav::decode(&bytes).map_err(|_| OPEN_FAILED.to_owned())?;
                self.buffer = AudioBuffer::from_channels(
                    decoded.channels,
                    decoded.sample_rate,
                    decoded.depth,
                );
                self.document_id = self.document_id.saturating_add(1);
                self.cached_overview = None;
                self.cached_waveform = None;
                self.file_path = Some(path);
                self.playhead_frame = 0;
                self.selection = None;
                self.view_start = 0.0;
                self.view_end = 1.0;
                self.error = None;
                self.reset_meters();
                self.dirty_publish = true;
                Ok(())
            },
            "save" => {
                self.stop_active(false);
                let raw = payload
                    .get("path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from)
                    .or_else(|| self.file_path.clone())
                    .ok_or("Missing destination `path`")?;
                let target = prepare_save(&raw.to_string_lossy(), &self.allowed_folders)?;
                let depth = payload
                    .get("depth")
                    .and_then(Value::as_str)
                    .and_then(BitDepth::parse)
                    .unwrap_or(self.buffer.depth);
                let bytes = wav::encode(&self.buffer.channels, self.buffer.sample_rate, depth)?;
                target.write_atomic(&bytes)?;
                self.buffer.depth = depth;
                self.buffer.mark_saved();
                self.file_path = Some(target.into_path());
                self.error = None;
                self.dirty_publish = true;
                Ok(())
            },
            "refresh-devices" => {
                self.refresh_devices();
                Ok(())
            },
            other => Err(format!("Unknown audio action `{other}`")),
        }
    }

    fn set_view(&mut self, start: f64, end: f64) {
        let mut s = start.clamp(0.0, 1.0);
        let mut e = end.clamp(0.0, 1.0);
        if e - s < MIN_VIEW_SPAN {
            let mid = (s + e) * 0.5;
            s = (mid - MIN_VIEW_SPAN * 0.5).clamp(0.0, 1.0 - MIN_VIEW_SPAN);
            e = (s + MIN_VIEW_SPAN).min(1.0);
        }
        self.view_start = s;
        self.view_end = e;
        self.dirty_publish = true;
    }

    fn zoom(&mut self, factor: f64, anchor: Option<f64>) {
        let current_span = (self.view_end - self.view_start).clamp(MIN_VIEW_SPAN, 1.0);
        let next_span = (current_span * factor).clamp(MIN_VIEW_SPAN, 1.0);
        let focus = anchor.unwrap_or_else(|| {
            let duration = self.buffer.duration();
            if duration > 0.0 {
                let frac = self.buffer.seconds_at(self.playhead_frame) / duration;
                if frac >= self.view_start && frac <= self.view_end {
                    return frac;
                }
            }
            (self.view_start + self.view_end) * 0.5
        });
        let ratio = if current_span > 0.0 {
            ((focus - self.view_start) / current_span).clamp(0.0, 1.0)
        } else {
            0.5
        };
        let mut s = focus - ratio * next_span;
        let mut e = s + next_span;
        if s < 0.0 {
            e = (e - s).min(1.0);
            s = 0.0;
        }
        if e > 1.0 {
            s = (s - (e - 1.0)).max(0.0);
            e = 1.0;
        }
        self.view_start = s;
        self.view_end = e;
        self.dirty_publish = true;
    }

    fn overview_peaks(&mut self) -> Vec<Value> {
        let doc = self.document_id;
        let rev = self.buffer.revision();
        if let Some((cached_doc, cached_rev, peaks)) = &self.cached_overview
            && *cached_doc == doc
            && *cached_rev == rev
        {
            return peaks.clone();
        }
        let peaks: Vec<Value> = self
            .buffer
            .peaks(0.0, 1.0, OVERVIEW_BUCKETS)
            .into_iter()
            .map(peaks_json)
            .collect();
        self.cached_overview = Some((doc, rev, peaks.clone()));
        peaks
    }

    fn viewport_peaks(&mut self) -> Vec<Value> {
        let doc = self.document_id;
        let rev = self.buffer.revision();
        let s_bits = self.view_start.to_bits();
        let e_bits = self.view_end.to_bits();
        if let Some((cached_doc, cached_rev, cs, ce, peaks)) = &self.cached_waveform
            && *cached_doc == doc
            && *cached_rev == rev
            && *cs == s_bits
            && *ce == e_bits
        {
            return peaks.clone();
        }
        let peaks: Vec<Value> = self
            .buffer
            .peaks(self.view_start, self.view_end, WAVEFORM_BUCKETS)
            .into_iter()
            .map(peaks_json)
            .collect();
        self.cached_waveform = Some((doc, rev, s_bits, e_bits, peaks.clone()));
        peaks
    }

    fn publish(&mut self, host: &Handle) {
        let state = match self.phase {
            Phase::Idle => "idle",
            Phase::Recording { .. } => "recording",
            Phase::Playing { .. } => "playing",
        };
        let mut public = json!({
            "available": !self.cached_inputs.is_empty(),
            "state": state,
        });
        if let Some(session_owner) = &self.session_owner {
            public["owner"] = json!(owner(session_owner));
        }
        if self.last_public.as_ref() != Some(&public) {
            host.publish_json(&public);
            self.last_public = Some(public);
        }

        // Private studio state (waveform peaks, live dBFS meters, device names,
        // document title) goes solely to the active authorized recorder mod.
        if let Some(recipient) = self.session_owner.clone() {
            let overview = self.overview_peaks();
            let waveform = self.viewport_peaks();
            let total_channels = self.buffer.channel_count();
            let levels: Vec<Value> = self
                .meters
                .iter()
                .enumerate()
                .map(|(idx, meter)| {
                    json!({
                        "name": channel_name(idx, self.meters.len()),
                        "level": round1(meter.level),
                        "peak": round1(meter.peak),
                    })
                })
                .collect();
            let inputs: Vec<Value> = self
                .cached_inputs
                .iter()
                .map(|device| {
                    json!({
                        "id": device.id,
                        "name": device.name,
                        "default": device.default,
                        "channels": device.channels,
                        "sample_rate": device.sample_rate,
                    })
                })
                .collect();

            let mut private = json!({
                "event": "audio",
                "state": state,
                "sample_rate": self.buffer.sample_rate,
                "channels": total_channels,
                "bit_depth": self.buffer.depth.as_str(),
                "duration": round3(self.buffer.duration()),
                "playhead": round3(self.buffer.seconds_at(self.playhead_frame)),
                "looping": self.looping,
                "edited": self.buffer.is_edited(),
                "can_undo": self.buffer.can_undo(),
                "can_redo": self.buffer.can_redo(),
                "view_start": round4(self.view_start),
                "view_end": round4(self.view_end),
                "levels": levels,
                "overview": overview,
                "waveform": waveform,
                "inputs": inputs,
            });
            if let Some((s, e)) = self.selection {
                private["selection"] = json!({
                    "start": round3(self.buffer.seconds_at(s)),
                    "end": round3(self.buffer.seconds_at(e)),
                });
            }
            if let Some(range) = self.recording_range {
                private["recording_range"] = json!({
                    "start": round3(range.start),
                    "end": round3(range.end),
                });
            }
            if let Some(device) = &self.input_device {
                private["input_device"] = json!(device);
            }
            if let Some(name) = self
                .file_path
                .as_ref()
                .and_then(|path| path.file_name())
                .and_then(|n| n.to_str())
            {
                private["file_name"] = json!(name);
            }
            if let Some(error) = &self.error {
                private["error"] = json!(error);
            }
            if let Ok(data) = from_json(&private) {
                host.send(&recipient, data);
            }
        }
        self.dirty_publish = false;
    }
}

impl Native for AudioProvider {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.recorders = Mods::from_settings(host.settings(), "recorders");
        self.allowed_folders = read_allowed_folders(host.settings());
        self.refresh_devices();
        self.publish(host);
        Ok(())
    }

    fn tick(&mut self, host: &Handle) {
        let devices_changed = self.sync_devices();
        if devices_changed {
            self.dirty_publish = true;
        }
        if !matches!(self.phase, Phase::Idle) {
            self.poll_active();
        }
        if self.dirty_publish {
            self.publish(host);
        }
    }

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let payload = to_json(&message);
        let action = payload
            .as_str()
            .or_else(|| payload.get("action").and_then(Value::as_str));
        let Some(action) = action else {
            return;
        };
        let reply_id = payload
            .get("id")
            .cloned()
            .unwrap_or_else(|| Value::String(action.to_owned()));

        if !self.recorders.allows(from) {
            let err = format!("`{}` isn't in the audio provider's recorders", owner(from));
            reply(host, from, reply_id, action, Err(err));
            return;
        }

        self.session_owner = Some(from.to_owned());
        let result = self.handle_action(action, &payload);
        if let Err(err) = &result {
            self.error = Some(err.clone());
            self.dirty_publish = true;
        }
        if self.dirty_publish {
            self.publish(host);
        }
        reply(host, from, reply_id, action, result);
    }
}

fn reply(host: &Handle, to: &str, id: Value, action: &str, result: Result<(), String>) {
    let body = match result {
        Ok(()) => json!({ "reply": id, "action": action, "ok": true }),
        Err(error) => json!({ "reply": id, "action": action, "ok": false, "error": error }),
    };
    if let Ok(data) = from_json(&body) {
        host.send(to, data);
    }
}

fn peaks_json(peaks: ChannelPeaks) -> Value {
    json!({
        "name": peaks.name,
        "min": peaks.min,
        "max": peaks.max,
    })
}

fn round1(value: f32) -> f32 {
    (value * 10.0).round() / 10.0
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn round4(value: f64) -> f64 {
    (value * 10_000.0).round() / 10_000.0
}
