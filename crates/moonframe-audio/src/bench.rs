//! Benchmarks for `moonframe-audio` hot paths (AGENTS.md):
//!   cargo test --release -p moonframe-audio bench -- --ignored --nocapture

use {
    super::*,
    moonframe_providers::{Events, from_json},
    serde_json::json,
    std::{hint::black_box, path::Path, time::Instant},
};

struct NoopBackend;

impl AudioBackend for NoopBackend {
    fn list_inputs(&self) -> Vec<DeviceInfo> {
        Vec::new()
    }

    fn start_record(&self, _device_id: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
        Err("noop".into())
    }

    fn start_play(
        &self,
        _channels: Vec<Vec<f32>>,
        _sample_rate: u32,
        _start_frame: usize,
        _end_frame: usize,
        _looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        Err("noop".into())
    }
}

fn synthetic_stereo(frames: usize) -> Vec<Vec<f32>> {
    let left: Vec<f32> = (0..frames)
        .map(|i| ((i as f32) * 0.013).sin() * 0.7)
        .collect();
    let right: Vec<f32> = (0..frames)
        .map(|i| ((i as f32) * 0.017).cos() * 0.65)
        .collect();
    vec![left, right]
}

fn median_us(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

#[test]
#[ignore = "performance benchmark; run with --release -- --ignored --nocapture"]
fn audio_hot_path_benchmarks() {
    // 1 minute stereo at 48 kHz (2,880,000 stereo frames ~ 23 MB per snapshot).
    let frames = 48_000 * 60;
    let stereo = synthetic_stereo(frames);
    let chunk = synthetic_stereo(4_800); // 100 ms recording tick chunk

    // 1. Playback peak publishing: uncached full rescan vs cached overview + viewport.
    let mut provider = AudioProvider::new(Arc::new(NoopBackend));
    provider.buffer = AudioBuffer::from_channels(stereo.clone(), 48_000, BitDepth::Pcm24);
    let events: Events = Arc::new(|_| {});
    let settings = from_json(&json!({ "recorders": ["bench"] })).unwrap();
    let host = Handle::new("audio", Path::new("."), settings, events);
    provider.session_owner = Some("bench".into());

    let mut uncached_peaks_us = Vec::with_capacity(20);
    for _ in 0..20 {
        let t0 = Instant::now();
        let ov = provider.buffer.peaks(0.0, 1.0, OVERVIEW_BUCKETS);
        let vw = provider.buffer.peaks(0.0, 1.0, WAVEFORM_BUCKETS);
        black_box((ov, vw));
        uncached_peaks_us.push(t0.elapsed().as_secs_f64() * 1e6);
    }

    // Prime cache once, then time cached playback ticks.
    black_box((provider.overview_peaks(), provider.viewport_peaks()));
    let mut cached_peaks_us = Vec::with_capacity(60);
    for _ in 0..60 {
        let t0 = Instant::now();
        let ov = provider.overview_peaks();
        let vw = provider.viewport_peaks();
        black_box((ov, vw));
        cached_peaks_us.push(t0.elapsed().as_secs_f64() * 1e6);
    }

    // 2. Recording tick with 5 undo snapshots in history:
    //    baseline (clone whole buffer + undo stack) vs incremental overwrite_at_raw.
    let mut with_history = AudioBuffer::from_channels(stereo, 48_000, BitDepth::Pcm24);
    for _ in 0..5 {
        with_history.push_undo();
    }

    let mut full_clone_tick_us = Vec::with_capacity(10);
    for step in 0..10 {
        let t0 = Instant::now();
        let mut cloned = with_history.clone();
        let end = cloned.overwrite_at(step * 4_800, &chunk, 48_000);
        black_box((cloned, end));
        full_clone_tick_us.push(t0.elapsed().as_secs_f64() * 1e6);
    }

    let mut incremental_tick_us = Vec::with_capacity(30);
    for step in 0..30 {
        let t0 = Instant::now();
        let end = with_history.overwrite_at_raw(step * 4_800, &chunk, 48_000);
        black_box(end);
        incremental_tick_us.push(t0.elapsed().as_secs_f64() * 1e6);
    }

    // 3. Streaming 44.1 kHz -> 48 kHz resampler cost per 100 ms stereo chunk.
    let chunk_44k = synthetic_stereo(4_410);
    let mut resampler = StreamResampler::new(44_100, 48_000);
    let mut resample_chunk_us = Vec::with_capacity(60);
    for _ in 0..60 {
        let t0 = Instant::now();
        let out = resampler.push(&chunk_44k);
        black_box(out);
        resample_chunk_us.push(t0.elapsed().as_secs_f64() * 1e6);
    }

    // Also time full publish() during playback (cached peaks + JSON dispatch).
    let mut publish_us = Vec::with_capacity(60);
    for frame in 0..60 {
        provider.playhead_frame = frame * 4_800;
        let t0 = Instant::now();
        provider.publish(&host);
        publish_us.push(t0.elapsed().as_secs_f64() * 1e6);
    }

    println!(
        "playback peaks (1m stereo 48kHz): uncached {:.2} ms -> cached {:.3} ms",
        median_us(uncached_peaks_us) / 1000.0,
        median_us(cached_peaks_us) / 1000.0,
    );
    println!(
        "recording tick (1m stereo 48kHz, 5 undo snapshots): full-clone {:.2} ms -> incremental {:.3} ms",
        median_us(full_clone_tick_us) / 1000.0,
        median_us(incremental_tick_us) / 1000.0,
    );
    println!(
        "stream resampler (44.1kHz -> 48kHz, 100ms stereo chunk): {:.3} ms",
        median_us(resample_chunk_us) / 1000.0,
    );
    println!(
        "playback publish() (cached peaks + private send): {:.3} ms",
        median_us(publish_us) / 1000.0,
    );
}
