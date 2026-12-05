//! Audio device discovery, real-time capture and real-time playback via cpal.
//! Each cpal stream lives on a dedicated background thread so the window thread
//! never blocks on CoreAudio / WASAPI / ALSA calls.

use {
    crate::buffer::{FLOOR_DB, level_db, resample_channels},
    cpal::{
        FromSample, SampleFormat, SizedSample, StreamConfig,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    },
    std::{
        sync::{
            Arc, Mutex, MutexGuard, PoisonError,
            atomic::{AtomicBool, AtomicUsize, Ordering},
            mpsc::{self, RecvTimeoutError},
        },
        thread,
        time::Duration,
    },
};

/// Maximum time to wait for a device stream to open.
const OPENING: Duration = Duration::from_secs(5);
/// Maximum undrained frames held in the capture queue (~10 s at 48 kHz) so a
/// stalled consumer cannot exhaust memory while long recordings keep running
/// cleanly as long as ticks drain normally.
const MAX_PENDING_FRAMES: usize = 48_000 * 10;

/// One audio input or output device reported by the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub default: bool,
    pub channels: u16,
    pub sample_rate: u32,
}

/// Live recording stream. Dropping it stops capture cleanly.
pub trait CaptureStream: Send {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> usize;
    /// Drains newly recorded planar frames since the last call.
    fn drain(&mut self) -> Vec<Vec<f32>>;
    /// Current per-channel dBFS levels.
    fn levels(&self) -> Vec<f32>;
    /// Fatal stream error, if the device disconnected or overflowed.
    fn problem(&self) -> Option<String>;
    /// Stops recording and returns any remaining buffered frames.
    fn stop(self: Box<Self>) -> Vec<Vec<f32>>;
}

/// Live playback stream. Dropping it stops playback cleanly.
pub trait PlaybackStream: Send {
    /// Current playhead frame in the original buffer's sample rate.
    fn playhead_frame(&self) -> usize;
    /// Current per-channel output dBFS levels.
    fn levels(&self) -> Vec<f32>;
    /// Updates looping behavior live while playback is active.
    fn set_looping(&self, looping: bool);
    /// Whether non-looping playback reached the end.
    fn finished(&self) -> bool;
    /// Fatal stream error, if the output device failed.
    fn problem(&self) -> Option<String>;
    fn stop(self: Box<Self>);
}

/// Hardware (or test mock) audio backend.
pub trait AudioBackend: Send + Sync {
    fn list_inputs(&self) -> Vec<DeviceInfo>;
    fn start_record(&self, device_id: Option<&str>) -> Result<Box<dyn CaptureStream>, String>;
    fn start_play(
        &self,
        channels: Vec<Vec<f32>>,
        sample_rate: u32,
        start_frame: usize,
        end_frame: usize,
        looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String>;
}

/// Real system audio backend on `cpal`.
pub struct SystemBackend;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn device_label(device: &cpal::Device) -> String {
    device
        .description()
        .map(|desc| desc.name().to_owned())
        .unwrap_or_else(|_| "Audio Device".into())
}

fn device_id(device: &cpal::Device, fallback: &str) -> String {
    device
        .id()
        .map(|id| id.to_string())
        .unwrap_or_else(|_| fallback.to_owned())
}

impl AudioBackend for SystemBackend {
    fn list_inputs(&self) -> Vec<DeviceInfo> {
        let host = cpal::default_host();
        let default_id = host
            .default_input_device()
            .map(|dev| device_id(&dev, &device_label(&dev)));
        let Ok(devices) = host.input_devices() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for device in devices {
            let name = device_label(&device);
            let id = device_id(&device, &name);
            let (channels, sample_rate) = device
                .default_input_config()
                .map(|cfg| (cfg.channels().min(2), cfg.sample_rate()))
                .unwrap_or((1, 48_000));
            let is_default = default_id.as_deref() == Some(id.as_str());
            out.push(DeviceInfo {
                id,
                name,
                default: is_default,
                channels,
                sample_rate,
            });
        }
        out
    }

    fn start_record(&self, wanted_id: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
        let shared = Arc::new(Mutex::new(CaptureShared::default()));
        let (opened, opening) = mpsc::channel::<Result<(u32, usize), String>>();
        let (stop, stopped) = mpsc::channel::<()>();
        let wanted = wanted_id.map(str::to_owned);
        let held = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || match open_input_stream(wanted.as_deref(), &held) {
                Ok((stream, rate, channels)) => {
                    let _ = opened.send(Ok((rate, channels)));
                    let _ = stopped.recv();
                    drop(stream);
                },
                Err(problem) => {
                    let _ = opened.send(Err(problem));
                },
            })
            .map_err(|error| format!("Could not start audio capture thread: {error}"))?;

        match opening.recv_timeout(OPENING) {
            Ok(Ok((sample_rate, channels))) => Ok(Box::new(RunningCapture {
                sample_rate,
                channels,
                shared,
                stop: Some(stop),
                thread: Some(thread),
            })),
            Ok(Err(problem)) => Err(problem),
            Err(RecvTimeoutError::Timeout) => Err("The audio input did not open in time".into()),
            Err(RecvTimeoutError::Disconnected) => {
                Err("The audio input stopped while opening".into())
            },
        }
    }

    fn start_play(
        &self,
        channels: Vec<Vec<f32>>,
        sample_rate: u32,
        start_frame: usize,
        end_frame: usize,
        looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        if channels.is_empty() || end_frame <= start_frame {
            return Err("Nothing to play".into());
        }
        let playhead = Arc::new(AtomicUsize::new(start_frame));
        let finished = Arc::new(AtomicBool::new(false));
        let looping_flag = Arc::new(AtomicBool::new(looping));
        let levels = Arc::new(Mutex::new(vec![FLOOR_DB; channels.len()]));
        let problem = Arc::new(Mutex::new(None));
        let (opened, opening) = mpsc::channel::<Result<(), String>>();
        let (stop, stopped) = mpsc::channel::<()>();

        let playhead_bg = Arc::clone(&playhead);
        let finished_bg = Arc::clone(&finished);
        let looping_bg = Arc::clone(&looping_flag);
        let levels_bg = Arc::clone(&levels);
        let problem_bg = Arc::clone(&problem);

        let thread = thread::Builder::new()
            .name("audio-playback".into())
            .spawn(move || {
                match open_output_stream(
                    channels,
                    sample_rate,
                    start_frame,
                    end_frame,
                    &looping_bg,
                    &playhead_bg,
                    &finished_bg,
                    &levels_bg,
                    &problem_bg,
                ) {
                    Ok(stream) => {
                        let _ = opened.send(Ok(()));
                        let _ = stopped.recv();
                        drop(stream);
                    },
                    Err(err) => {
                        let _ = opened.send(Err(err));
                    },
                }
            })
            .map_err(|error| format!("Could not start audio playback thread: {error}"))?;

        match opening.recv_timeout(OPENING) {
            Ok(Ok(())) => Ok(Box::new(RunningPlayback {
                playhead,
                finished,
                looping: looping_flag,
                levels,
                problem,
                stop: Some(stop),
                thread: Some(thread),
            })),
            Ok(Err(err)) => Err(err),
            Err(RecvTimeoutError::Timeout) => Err("The audio output did not open in time".into()),
            Err(RecvTimeoutError::Disconnected) => {
                Err("The audio output stopped while opening".into())
            },
        }
    }
}

#[derive(Default)]
struct CaptureShared {
    pending: Vec<Vec<f32>>,
    levels: Vec<f32>,
    problem: Option<String>,
}

struct RunningCapture {
    sample_rate: u32,
    channels: usize,
    shared: Arc<Mutex<CaptureShared>>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl RunningCapture {
    fn shutdown(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl CaptureStream for RunningCapture {
    fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    fn channels(&self) -> usize {
        self.channels
    }

    fn drain(&mut self) -> Vec<Vec<f32>> {
        let mut shared = lock(&self.shared);
        let mut out = vec![Vec::new(); self.channels];
        for (dst, src) in out.iter_mut().zip(&mut shared.pending) {
            std::mem::swap(dst, src);
        }
        out
    }

    fn levels(&self) -> Vec<f32> {
        lock(&self.shared).levels.clone()
    }

    fn problem(&self) -> Option<String> {
        lock(&self.shared).problem.clone()
    }

    fn stop(mut self: Box<Self>) -> Vec<Vec<f32>> {
        self.shutdown();
        self.drain()
    }
}

impl Drop for RunningCapture {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct RunningPlayback {
    playhead: Arc<AtomicUsize>,
    finished: Arc<AtomicBool>,
    looping: Arc<AtomicBool>,
    levels: Arc<Mutex<Vec<f32>>>,
    problem: Arc<Mutex<Option<String>>>,
    stop: Option<mpsc::Sender<()>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl RunningPlayback {
    fn shutdown(&mut self) {
        self.stop.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl PlaybackStream for RunningPlayback {
    fn playhead_frame(&self) -> usize {
        self.playhead.load(Ordering::Relaxed)
    }

    fn levels(&self) -> Vec<f32> {
        lock(&self.levels).clone()
    }

    fn set_looping(&self, looping: bool) {
        self.looping.store(looping, Ordering::Relaxed);
    }

    fn finished(&self) -> bool {
        self.finished.load(Ordering::Relaxed)
    }

    fn problem(&self) -> Option<String> {
        lock(&self.problem).clone()
    }

    fn stop(mut self: Box<Self>) {
        self.shutdown();
    }
}

impl Drop for RunningPlayback {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn select_input_device(wanted_id: Option<&str>) -> Result<cpal::Device, String> {
    let host = cpal::default_host();
    if let Some(wanted) = wanted_id
        && let Ok(devices) = host.input_devices()
    {
        for device in devices {
            let name = device_label(&device);
            let id = device_id(&device, &name);
            if id == wanted || name == wanted {
                return Ok(device);
            }
        }
    }
    host.default_input_device()
        .ok_or_else(|| "No audio input device found".into())
}

fn open_input_stream(
    wanted_id: Option<&str>,
    shared: &Arc<Mutex<CaptureShared>>,
) -> Result<(cpal::Stream, u32, usize), String> {
    let device = select_input_device(wanted_id)?;
    let supported = device
        .default_input_config()
        .map_err(|error| format!("Could not read audio input format: {error}"))?;
    let format = supported.sample_format();
    let config = supported.config();
    let recorded_channels = usize::from(config.channels).clamp(1, 2);
    {
        let mut guard = lock(shared);
        guard.pending = vec![Vec::new(); recorded_channels];
        guard.levels = vec![FLOOR_DB; recorded_channels];
    }
    let stream = match format {
        SampleFormat::F32 => build_input::<f32>(&device, &config, recorded_channels, shared),
        SampleFormat::F64 => build_input::<f64>(&device, &config, recorded_channels, shared),
        SampleFormat::I8 => build_input::<i8>(&device, &config, recorded_channels, shared),
        SampleFormat::I16 => build_input::<i16>(&device, &config, recorded_channels, shared),
        SampleFormat::I32 => build_input::<i32>(&device, &config, recorded_channels, shared),
        SampleFormat::U8 => build_input::<u8>(&device, &config, recorded_channels, shared),
        SampleFormat::U16 => build_input::<u16>(&device, &config, recorded_channels, shared),
        SampleFormat::U32 => build_input::<u32>(&device, &config, recorded_channels, shared),
        other => return Err(format!("Audio input format {other} is not supported")),
    }?;
    stream
        .play()
        .map_err(|error| format!("Could not start audio capture: {error}"))?;
    Ok((stream, config.sample_rate, recorded_channels))
}

fn build_input<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    recorded_channels: usize,
    shared: &Arc<Mutex<CaptureShared>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let raw_channels = usize::from(config.channels).max(1);
    let capturing = Arc::clone(shared);
    let failing = Arc::clone(shared);
    device
        .build_input_stream::<T, _, _>(
            *config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                let frame_count = data.len() / raw_channels;
                if frame_count == 0 {
                    return;
                }
                let mut block = vec![Vec::with_capacity(frame_count); recorded_channels];
                for frame in data.chunks_exact(raw_channels) {
                    for (ch, out) in block.iter_mut().enumerate() {
                        let sample = frame.get(ch).copied().map_or(0.0, T::to_sample::<f32>);
                        out.push(sample);
                    }
                }
                let levels: Vec<f32> = block.iter().map(|ch| level_db(ch)).collect();
                let mut guard = lock(&capturing);
                guard.levels = levels;
                let queued = guard.pending.first().map_or(0, Vec::len);
                let room = MAX_PENDING_FRAMES.saturating_sub(queued);
                let take = frame_count.min(room);
                if take > 0 {
                    for (dest, src) in guard.pending.iter_mut().zip(&block) {
                        dest.extend_from_slice(&src[..take]);
                    }
                }
                if take < frame_count && guard.problem.is_none() {
                    guard.problem = Some("Audio capture buffer overflowed".into());
                }
            },
            move |error| {
                lock(&failing).problem = Some(format!("Audio input stopped: {error}"));
            },
            None,
        )
        .map_err(|error| format!("Could not open audio input: {error}"))
}

#[allow(clippy::too_many_arguments)]
fn open_output_stream(
    channels: Vec<Vec<f32>>,
    source_rate: u32,
    start_frame: usize,
    end_frame: usize,
    looping: &Arc<AtomicBool>,
    playhead: &Arc<AtomicUsize>,
    finished: &Arc<AtomicBool>,
    levels: &Arc<Mutex<Vec<f32>>>,
    problem: &Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| "No audio output device found".to_owned())?;
    let supported = device
        .default_output_config()
        .map_err(|error| format!("Could not read audio output format: {error}"))?;
    let format = supported.sample_format();
    let config = supported.config();
    let out_rate = config.sample_rate.max(1);

    let slice: Vec<Vec<f32>> = channels
        .iter()
        .map(|ch| {
            let s = start_frame.min(ch.len());
            let e = end_frame.min(ch.len()).max(s);
            ch[s..e].to_vec()
        })
        .collect();
    let resampled = resample_channels(&slice, source_rate, out_rate);
    let total_out_frames = resampled.first().map_or(0, Vec::len);
    if total_out_frames == 0 {
        finished.store(true, Ordering::Relaxed);
        return Err("Selection is empty".into());
    }

    let state = Arc::new(Mutex::new(PlaybackState {
        channels: resampled,
        cursor: 0,
        start_frame,
        source_span: end_frame.saturating_sub(start_frame),
        total_out_frames,
        looping: Arc::clone(looping),
        playhead: Arc::clone(playhead),
        finished: Arc::clone(finished),
        levels: Arc::clone(levels),
    }));

    let stream = match format {
        SampleFormat::F32 => build_output::<f32>(&device, &config, &state, problem),
        SampleFormat::F64 => build_output::<f64>(&device, &config, &state, problem),
        SampleFormat::I8 => build_output::<i8>(&device, &config, &state, problem),
        SampleFormat::I16 => build_output::<i16>(&device, &config, &state, problem),
        SampleFormat::I32 => build_output::<i32>(&device, &config, &state, problem),
        SampleFormat::U8 => build_output::<u8>(&device, &config, &state, problem),
        SampleFormat::U16 => build_output::<u16>(&device, &config, &state, problem),
        SampleFormat::U32 => build_output::<u32>(&device, &config, &state, problem),
        other => return Err(format!("Audio output format {other} is not supported")),
    }?;
    stream
        .play()
        .map_err(|error| format!("Could not start audio playback: {error}"))?;
    Ok(stream)
}

struct PlaybackState {
    channels: Vec<Vec<f32>>,
    cursor: usize,
    start_frame: usize,
    source_span: usize,
    total_out_frames: usize,
    looping: Arc<AtomicBool>,
    playhead: Arc<AtomicUsize>,
    finished: Arc<AtomicBool>,
    levels: Arc<Mutex<Vec<f32>>>,
}

fn build_output<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    state: &Arc<Mutex<PlaybackState>>,
    problem: &Arc<Mutex<Option<String>>>,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    let out_channels = usize::from(config.channels).max(1);
    let playing = Arc::clone(state);
    let failing = Arc::clone(problem);
    device
        .build_output_stream::<T, _, _>(
            *config,
            move |data: &mut [T], _: &cpal::OutputCallbackInfo| {
                let mut guard = lock(&playing);
                let src_channels = guard.channels.len().max(1);
                let frame_count = data.len() / out_channels;
                let mut meter = vec![Vec::with_capacity(frame_count); src_channels];

                for frame in data.chunks_exact_mut(out_channels) {
                    if guard.cursor >= guard.total_out_frames {
                        if guard.looping.load(Ordering::Relaxed) && guard.total_out_frames > 0 {
                            guard.cursor = 0;
                        } else {
                            guard.finished.store(true, Ordering::Relaxed);
                            for slot in frame.iter_mut() {
                                *slot = T::from_sample(0.0f32);
                            }
                            continue;
                        }
                    }
                    let idx = guard.cursor;
                    for (ch, slot) in frame.iter_mut().enumerate() {
                        let sample = guard.channels[ch.min(src_channels - 1)][idx];
                        *slot = T::from_sample(sample.clamp(-1.0, 1.0));
                    }
                    for (ch, samples) in meter.iter_mut().enumerate() {
                        samples.push(guard.channels[ch][idx]);
                    }
                    guard.cursor += 1;
                }

                let progress = if guard.total_out_frames > 0 {
                    guard.cursor as f64 / guard.total_out_frames as f64
                } else {
                    1.0
                };
                let frame_now =
                    guard.start_frame + (progress * guard.source_span as f64).round() as usize;
                guard.playhead.store(frame_now, Ordering::Relaxed);
                let dbs: Vec<f32> = meter.iter().map(|ch| level_db(ch)).collect();
                *lock(&guard.levels) = dbs;
            },
            move |error| {
                *lock(&failing) = Some(format!("Audio output stopped: {error}"));
            },
            None,
        )
        .map_err(|error| format!("Could not open audio output: {error}"))
}
