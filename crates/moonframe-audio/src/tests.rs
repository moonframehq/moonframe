#[cfg(unix)]
use crate::files::{MAX_WAV_OPEN_BYTES, open_wav, prepare_save};
use {
    super::*,
    crate::files::OPEN_FAILED,
    moonframe_providers::{Event, Events, from_json},
    serde_json::json,
    std::{
        fs,
        path::Path,
        sync::atomic::{AtomicBool, AtomicUsize},
    },
};

struct MockCapture {
    rate: u32,
    channels: usize,
    chunks: Vec<Vec<Vec<f32>>>,
    level_db: f32,
}

impl CaptureStream for MockCapture {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> usize {
        self.channels
    }

    fn drain(&mut self) -> Vec<Vec<f32>> {
        if self.chunks.is_empty() {
            vec![Vec::new(); self.channels]
        } else {
            self.chunks.remove(0)
        }
    }

    fn levels(&self) -> Vec<f32> {
        vec![self.level_db; self.channels]
    }

    fn problem(&self) -> Option<String> {
        None
    }

    fn stop(mut self: Box<Self>) -> Vec<Vec<f32>> {
        let mut out = vec![Vec::new(); self.channels];
        for chunk in self.chunks.drain(..) {
            for (dst, src) in out.iter_mut().zip(chunk) {
                dst.extend(src);
            }
        }
        out
    }
}

struct MockPlayback {
    stops: Arc<AtomicUsize>,
    frame: usize,
    looping: Arc<AtomicBool>,
    done: Arc<AtomicBool>,
    channels: usize,
}

impl PlaybackStream for MockPlayback {
    fn playhead_frame(&self) -> usize {
        self.frame
    }

    fn levels(&self) -> Vec<f32> {
        vec![-12.0; self.channels]
    }

    fn set_looping(&self, looping: bool) {
        self.looping.store(looping, Ordering::Relaxed);
    }

    fn finished(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }

    fn problem(&self) -> Option<String> {
        None
    }

    fn stop(self: Box<Self>) {
        self.stops.fetch_add(1, Ordering::Relaxed);
    }
}

struct MockBackend {
    take: Mutex<Vec<Vec<f32>>>,
    rate: u32,
    devices: Vec<DeviceInfo>,
    play_done: Arc<AtomicBool>,
    stops: Arc<AtomicUsize>,
    play_looping: Arc<AtomicBool>,
}

impl MockBackend {
    fn stereo(rate: u32, frames: usize, amp: f32) -> Self {
        let left: Vec<f32> = (0..frames).map(|i| (i as f32 * 0.05).sin() * amp).collect();
        let right: Vec<f32> = (0..frames).map(|i| (i as f32 * 0.07).cos() * amp).collect();
        Self {
            take: Mutex::new(vec![left, right]),
            rate,
            devices: vec![
                DeviceInfo {
                    id: "mic-builtin".into(),
                    name: "MacBook Pro Microphone".into(),
                    default: true,
                    channels: 2,
                    sample_rate: rate,
                },
                DeviceInfo {
                    id: "mic-studio".into(),
                    name: "Studio Audio".into(),
                    default: false,
                    channels: 2,
                    sample_rate: rate,
                },
            ],
            play_done: Arc::new(AtomicBool::new(false)),
            stops: Arc::default(),
            play_looping: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl AudioBackend for MockBackend {
    fn list_inputs(&self) -> Vec<DeviceInfo> {
        self.devices.clone()
    }

    fn start_record(&self, _device_id: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
        let samples = lock(&self.take).clone();
        let channels = samples.len();
        Ok(Box::new(MockCapture {
            rate: self.rate,
            channels,
            chunks: vec![samples],
            level_db: -14.0,
        }))
    }

    fn start_play(
        &self,
        channels: Vec<Vec<f32>>,
        _sample_rate: u32,
        start_frame: usize,
        end_frame: usize,
        looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        self.play_looping.store(looping, Ordering::Relaxed);
        let mid = start_frame + (end_frame - start_frame) / 2;
        Ok(Box::new(MockPlayback {
            frame: mid,
            stops: self.stops.clone(),
            looping: Arc::clone(&self.play_looping),
            done: Arc::clone(&self.play_done),
            channels: channels.len(),
        }))
    }
}

#[test]
fn wav_round_trip_all_three_bit_depths_stereo_and_mono() {
    let rate = 48_000;
    let frames = 256;
    let left: Vec<f32> = (0..frames)
        .map(|i| ((i as f32 / 16.0).sin() * 0.8).clamp(-1.0, 1.0))
        .collect();
    let right: Vec<f32> = (0..frames)
        .map(|i| ((i as f32 / 23.0).cos() * 0.6).clamp(-1.0, 1.0))
        .collect();

    for (channels, label) in [
        (vec![left.clone()], "mono"),
        (vec![left.clone(), right.clone()], "stereo"),
    ] {
        for (depth, tol) in [
            (BitDepth::Pcm16, 1.5e-4),
            (BitDepth::Pcm24, 1.0e-6),
            (BitDepth::Float32, 1.0e-7),
        ] {
            let encoded = wav::encode(&channels, rate, depth).unwrap();
            let decoded = wav::decode(&encoded).unwrap();
            assert_eq!(decoded.sample_rate, rate, "{label} {depth:?}");
            assert_eq!(decoded.depth, depth, "{label} {depth:?}");
            assert_eq!(decoded.channels.len(), channels.len(), "{label} {depth:?}");
            for (ch_expected, ch_actual) in channels.iter().zip(&decoded.channels) {
                assert_eq!(ch_actual.len(), ch_expected.len());
                for (a, b) in ch_expected.iter().zip(ch_actual) {
                    assert!(
                        (a - b).abs() <= tol,
                        "{label} {depth:?}: expected {a}, got {b}"
                    );
                }
            }
        }
    }
}

#[test]
fn wav_pcm_samples_do_not_drift_and_odd_mono_24bit_is_padded() {
    // Exact boundary values in 16-bit and 24-bit PCM must round-trip without drift.
    let pcm16_boundary = vec![vec![
        -1.0,
        -32_767.0 / 32_768.0,
        -1.0 / 32_768.0,
        0.0,
        1.0 / 32_768.0,
        32_767.0 / 32_768.0,
    ]];
    let once16 = wav::encode(&pcm16_boundary, 48_000, BitDepth::Pcm16).unwrap();
    let dec16 = wav::decode(&once16).unwrap();
    let twice16 = wav::encode(&dec16.channels, 48_000, BitDepth::Pcm16).unwrap();
    assert_eq!(
        once16, twice16,
        "16-bit PCM open/save must be bit-identical"
    );

    // Odd-length mono 24-bit export (3 frames * 3 bytes = 9 data bytes -> 1 pad byte).
    let pcm24_odd = vec![vec![-1.0, 0.0, 8_388_607.0 / 8_388_608.0]];
    let once24 = wav::encode(&pcm24_odd, 48_000, BitDepth::Pcm24).unwrap();
    assert_eq!(once24.len() % 2, 0, "RIFF file must have even byte length");
    let riff_size = u32::from_le_bytes([once24[4], once24[5], once24[6], once24[7]]) as usize;
    let data_size = u32::from_le_bytes([once24[40], once24[41], once24[42], once24[43]]) as usize;
    assert_eq!(data_size, 9);
    assert_eq!(riff_size, once24.len() - 8);
    assert_eq!(*once24.last().unwrap(), 0);
    let dec24 = wav::decode(&once24).unwrap();
    assert_eq!(dec24.channels[0].len(), 3);
    let twice24 = wav::encode(&dec24.channels, 48_000, BitDepth::Pcm24).unwrap();
    assert_eq!(
        once24, twice24,
        "24-bit PCM open/save must be bit-identical"
    );
}

#[test]
fn buffer_edit_punch_in_crop_delete_undo_redo_and_saved_dirty_state() {
    let mut buf = AudioBuffer::empty(1000, 2);
    assert!(!buf.is_edited());

    let initial = vec![vec![0.5; 1000], vec![-0.5; 1000]];
    buf.push_undo();
    let end = buf.overwrite_at(0, &initial, 1000);
    assert_eq!(end, 1000);
    assert_eq!(buf.frames(), 1000);
    assert!(buf.is_edited());

    // Record -> save -> undo must stay edited because disk holds the saved audio,
    // and redo back to the saved revision clears edited.
    buf.mark_saved();
    assert!(!buf.is_edited());
    assert!(buf.undo());
    assert_eq!(buf.frames(), 0);
    assert!(buf.is_edited());
    assert!(buf.redo());
    assert_eq!(buf.frames(), 1000);
    assert!(!buf.is_edited());

    // Punch-in overwrite from 250..500 without changing total length
    buf.push_undo();
    let punch = vec![vec![0.9; 250], vec![-0.9; 250]];
    let end2 = buf.overwrite_at(250, &punch, 1000);
    assert_eq!(end2, 500);
    assert_eq!(buf.frames(), 1000);
    assert!((buf.channels[0][300] - 0.9).abs() < 1e-6);
    assert!((buf.channels[0][600] - 0.5).abs() < 1e-6);

    // Replace selection 200..400 with shorter 50-frame take
    buf.push_undo();
    let short = vec![vec![0.25; 50], vec![-0.25; 50]];
    let end3 = buf.replace_range(200, 400, &short, 1000);
    assert_eq!(end3, 250);
    assert_eq!(buf.frames(), 850);

    // Delete 100..200
    assert!(buf.delete_range(100, 200));
    assert_eq!(buf.frames(), 750);

    // Crop 0..300
    assert!(buf.crop_range(0, 300));
    assert_eq!(buf.frames(), 300);

    // Undo back through crop, delete, replace
    assert!(buf.undo());
    assert_eq!(buf.frames(), 750);
    assert!(buf.undo());
    assert_eq!(buf.frames(), 850);
    assert!(buf.undo());
    assert_eq!(buf.frames(), 1000);

    // Redo forward
    assert!(buf.redo());
    assert_eq!(buf.frames(), 850);

    // Peak envelope extracts exact min/max bounds
    let peaks = buf.peaks(0.0, 1.0, 10);
    assert_eq!(peaks.len(), 2);
    assert_eq!(peaks[0].name, "L");
    assert_eq!(peaks[1].name, "R");
    assert_eq!(peaks[0].max.len(), 10);
    assert!(peaks[0].max.iter().any(|&v| v > 0.4));
    assert!(peaks[1].min.iter().any(|&v| v < -0.4));
}

#[test]
fn provider_record_live_loop_bit_depth_folder_confinement_and_privacy() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();

    let backend = Arc::new(MockBackend::stereo(48_000, 4800, 0.7));
    let mut provider = AudioProvider::new(Arc::clone(&backend) as Arc<dyn AudioBackend>);
    let events_seen = Arc::new(Mutex::new(Vec::new()));
    let events: Events = {
        let seen = Arc::clone(&events_seen);
        Arc::new(move |event| lock(&seen).push(event))
    };
    let settings = from_json(&json!({
        "recorders": ["recorder"],
        "folders": [dir.path().to_string_lossy()],
    }))
    .unwrap();
    let host = Handle::new("audio", Path::new("."), settings, events);

    provider.start(&host).unwrap();

    // Unlisted mod is refused for every action including refresh-devices.
    provider.receive(
        &host,
        "untrusted",
        from_json(&json!({ "action": "refresh-devices" })).unwrap(),
    );
    assert!(matches!(
        lock(&events_seen).last(),
        Some(Event::Sent { to, msg, .. })
            if to == "untrusted" && to_json(msg)["ok"] == false
    ));

    // Trusted mod records, changes bit depth mid-recording (must persist!), stops.
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "record" })).unwrap(),
    );
    provider.tick(&host);
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "set-bit-depth", "depth": "32-bit float" })).unwrap(),
    );
    provider.tick(&host);
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "stop" })).unwrap(),
    );
    assert_eq!(provider.buffer.frames(), 4800);
    assert_eq!(provider.buffer.depth, BitDepth::Float32);
    assert!(provider.buffer.can_undo());

    // Public `app.audio` publish never leaks waveform peaks, levels, inputs, or paths.
    for event in lock(&events_seen).iter() {
        if let Event::Published { data, .. } = event {
            let val = to_json(data);
            assert!(val.get("waveform").is_none());
            assert!(val.get("overview").is_none());
            assert!(val.get("levels").is_none());
            assert!(val.get("inputs").is_none());
            assert!(val.get("file_path").is_none());
            assert!(val.get("file_name").is_none());
        }
    }

    // Play and toggle loop live: running stream must observe loop change immediately.
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "return-to-start" })).unwrap(),
    );
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "play" })).unwrap(),
    );
    assert!(!backend.play_looping.load(Ordering::Relaxed));
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "toggle-loop" })).unwrap(),
    );
    assert!(backend.play_looping.load(Ordering::Relaxed));
    provider.tick(&host);
    assert!(provider.playhead_frame > 0);
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "stop" })).unwrap(),
    );
    assert_eq!(provider.playhead_frame, 0);

    // Saving outside allowed folders (existing or missing) returns one uniform error.
    let outside_wav = outside.path().join("escape.wav");
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "save", "path": outside_wav.to_string_lossy() })).unwrap(),
    );
    assert!(!outside_wav.exists());
    let save_err_existing = provider.error.clone();

    let missing_dir_wav = outside.path().join("no-such-dir").join("probe.wav");
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "save", "path": missing_dir_wav.to_string_lossy() })).unwrap(),
    );
    assert_eq!(save_err_existing, provider.error);

    let non_wav = dir.path().join("script.sh");
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "save", "path": non_wav.to_string_lossy() })).unwrap(),
    );
    assert!(!non_wav.exists());

    // Saving inside allowed folder succeeds and reloads cleanly.
    let wav_path = dir.path().join("take.wav");
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "save", "path": wav_path.to_string_lossy() })).unwrap(),
    );
    assert!(wav_path.exists());
    assert!(!provider.buffer.is_edited());

    // Undo after save marks buffer edited again.
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "undo" })).unwrap(),
    );
    assert_eq!(provider.buffer.frames(), 0);
    assert!(provider.buffer.is_edited());

    // Open returns uniform error for missing and out-of-root paths.
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "open", "path": outside_wav.to_string_lossy() })).unwrap(),
    );
    let err_outside = provider.error.clone();
    provider.receive(
        &host,
        "recorder",
        from_json(
            &json!({ "action": "open", "path": dir.path().join("missing.wav").to_string_lossy() }),
        )
        .unwrap(),
    );
    assert_eq!(err_outside, provider.error);

    // Open allowed WAV file succeeds.
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "open", "path": wav_path.to_string_lossy() })).unwrap(),
    );
    assert_eq!(provider.buffer.frames(), 4800);
    assert_eq!(provider.buffer.depth, BitDepth::Float32);
    assert!(!provider.buffer.is_edited());
}

#[test]
fn opening_multiple_files_invalidates_cached_waveforms() {
    let dir = tempfile::tempdir().unwrap();
    let wav_a = dir.path().join("quiet.wav");
    let wav_b = dir.path().join("loud.wav");
    let quiet = vec![vec![0.1; 1000], vec![0.1; 1000]];
    let loud = vec![vec![0.9; 1000], vec![0.9; 1000]];
    fs::write(
        &wav_a,
        wav::encode(&quiet, 48_000, BitDepth::Pcm16).unwrap(),
    )
    .unwrap();
    fs::write(&wav_b, wav::encode(&loud, 48_000, BitDepth::Pcm16).unwrap()).unwrap();

    let backend = Arc::new(MockBackend::stereo(48_000, 4800, 0.7));
    let mut provider = AudioProvider::new(backend);
    let events_seen = Arc::new(Mutex::new(Vec::new()));
    let events: Events = {
        let seen = Arc::clone(&events_seen);
        Arc::new(move |event| lock(&seen).push(event))
    };
    let settings = from_json(&json!({
        "recorders": ["recorder"],
        "folders": [dir.path().to_string_lossy()],
    }))
    .unwrap();
    let host = Handle::new("audio", Path::new("."), settings, events);
    provider.start(&host).unwrap();

    let last_audio_event = || {
        lock(&events_seen)
            .iter()
            .rev()
            .find_map(|ev| match ev {
                Event::Sent { to, msg, .. } if to == "recorder" => {
                    let v = to_json(msg);
                    (v.get("event").and_then(Value::as_str) == Some("audio")).then_some(v)
                },
                _ => None,
            })
            .unwrap()
    };

    // Subscribe on the empty buffer first (primes revision=0 cache with empty peaks).
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "subscribe" })).unwrap(),
    );
    assert!(
        last_audio_event()["waveform"][0]["max"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // Open quiet file: waveform must reflect ~0.1, NOT stale empty cache.
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "open", "path": wav_a.to_string_lossy() })).unwrap(),
    );
    let max_a = last_audio_event()["waveform"][0]["max"][0]
        .as_f64()
        .unwrap();
    assert!((max_a - 0.1).abs() < 0.02, "expected ~0.1, got {max_a}");

    // Open loud file: waveform must reflect ~0.9, NOT stale quiet file.
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "open", "path": wav_b.to_string_lossy() })).unwrap(),
    );
    let max_b = last_audio_event()["waveform"][0]["max"][0]
        .as_f64()
        .unwrap();
    assert!((max_b - 0.9).abs() < 0.02, "expected ~0.9, got {max_b}");
}

#[test]
fn stream_resampler_matches_continuous_resampling_across_uneven_chunks() {
    for (from_rate, to_rate, total_frames, chunk_sizes) in [
        (
            44_100u32,
            48_000u32,
            2_400usize,
            &[137usize, 293, 511, 73, 419, 199, 601, 167][..],
        ),
        (
            48_000,
            44_100,
            2_400,
            &[137, 293, 511, 73, 419, 199, 601, 167][..],
        ),
        // Short take with 4x downsampling (14 frames -> exactly 3 frames, no extra sample).
        (192_000, 48_000, 14, &[5, 4, 5][..]),
        (192_000, 48_000, 14, &[14][..]),
        // Chunks that hit the output cap and continue across subsequent drains.
        (192_000, 48_000, 4, &[2, 2][..]),
        (192_000, 48_000, 2_052, &[1_026, 1_026][..]),
        (192_000, 48_000, 20, &[1, 2, 1, 3, 2, 1][..]),
        (48_000, 192_000, 14, &[3, 6, 5][..]),
    ] {
        let left: Vec<f32> = (0..total_frames)
            .map(|i| (i as f32 * 0.031).sin() * 0.8)
            .collect();
        let right: Vec<f32> = (0..total_frames)
            .map(|i| (i as f32 * 0.019).cos() * 0.6)
            .collect();
        let whole = vec![left.clone(), right.clone()];

        let expected = buffer::resample_channels(&whole, from_rate, to_rate);

        let mut resampler = StreamResampler::new(from_rate, to_rate);
        let mut streamed = [Vec::new(), Vec::new()];
        let mut cursor = 0;
        let mut idx = 0;
        while cursor < total_frames {
            let take = chunk_sizes[idx % chunk_sizes.len()].min(total_frames - cursor);
            idx += 1;
            let chunk = vec![
                left[cursor..cursor + take].to_vec(),
                right[cursor..cursor + take].to_vec(),
            ];
            let part = resampler.push(&chunk);
            for (dst, src) in streamed.iter_mut().zip(part) {
                dst.extend(src);
            }
            cursor += take;
        }
        let tail = resampler.flush();
        for (dst, src) in streamed.iter_mut().zip(tail) {
            dst.extend(src);
        }

        assert_eq!(
            streamed[0].len(),
            expected[0].len(),
            "{from_rate}->{to_rate} ({total_frames} frames): length mismatch"
        );
        for ch in 0..2 {
            for (i, (&a, &b)) in streamed[ch].iter().zip(&expected[ch]).enumerate() {
                assert!(
                    (a - b).abs() < 1e-5,
                    "{from_rate}->{to_rate} ch {ch} sample {i}: streamed {a} != continuous {b}"
                );
            }
        }
    }

    // Explicit regression check: [0, 1, 0, 0] at 192 kHz -> 48 kHz in two 2-frame chunks -> [0.0].
    let mut r = StreamResampler::new(192_000, 48_000);
    let mut out = Vec::new();
    for part in [
        r.push(&[vec![0.0, 1.0]]),
        r.push(&[vec![0.0, 0.0]]),
        r.flush(),
    ] {
        if let Some(ch) = part.first() {
            out.extend_from_slice(ch);
        }
    }
    assert_eq!(out, vec![0.0]);
}

#[cfg(unix)]
#[test]
fn open_rejects_oversized_and_symlinked_wav_files() {
    use crate::files::{MAX_WAV_OPEN_BYTES, open_wav};

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();

    // Small file: open_wav accepts at the exact limit and rejects above it.
    let small = root.join("small.wav");
    fs::write(&small, [0u8; 16]).unwrap();
    let (_, bytes) = open_wav(&small.to_string_lossy(), std::slice::from_ref(&root), 16).unwrap();
    assert_eq!(bytes.len(), 16);
    assert_eq!(
        open_wav(&small.to_string_lossy(), std::slice::from_ref(&root), 15).unwrap_err(),
        OPEN_FAILED
    );

    // Symlink inside the allowed folder pointing outside is rejected.
    let secret = outside.path().join("secret.wav");
    fs::write(&secret, [1u8; 16]).unwrap();
    let link = root.join("link.wav");
    std::os::unix::fs::symlink(&secret, &link).unwrap();
    assert_eq!(
        open_wav(&link.to_string_lossy(), std::slice::from_ref(&root), 64).unwrap_err(),
        OPEN_FAILED
    );

    // Sparse file one byte past MAX_WAV_OPEN_BYTES: rejected before reading.
    let giant = root.join("giant.wav");
    let f = fs::File::create(&giant).unwrap();
    f.set_len(MAX_WAV_OPEN_BYTES + 1).unwrap();
    drop(f);
    assert_eq!(
        open_wav(&giant.to_string_lossy(), &[root], MAX_WAV_OPEN_BYTES).unwrap_err(),
        OPEN_FAILED
    );
}

#[cfg(unix)]
#[test]
fn save_is_pinned_to_verified_directory_handle() {
    use crate::files::prepare_save;

    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let sub = root.join("sub");
    fs::create_dir(&sub).unwrap();

    let target = prepare_save(
        &sub.join("take.wav").to_string_lossy(),
        std::slice::from_ref(&root),
    )
    .unwrap();

    // Simulate a TOCTOU directory swap after validation: move `sub` aside and
    // plant a symlink at `sub` pointing outside the allowed folder.
    let moved = root.join("moved");
    fs::rename(&sub, &moved).unwrap();
    std::os::unix::fs::symlink(outside.path(), &sub).unwrap();

    // Writing through the pinned directory handle must land in the original
    // verified directory (`moved`), never in `outside`.
    target.write_atomic(b"RIFFdemo").unwrap();
    assert!(!outside.path().join("take.wav").exists());
    assert_eq!(fs::read(moved.join("take.wav")).unwrap(), b"RIFFdemo");
}

#[test]
fn buffer_caps_undo_history_memory_and_recording_length() {
    let mut buf = AudioBuffer::from_channels(
        vec![vec![0.5; 100], vec![0.5; 100]],
        48_000,
        BitDepth::Pcm24,
    );
    // Stereo buffer: 200 samples total (100 frames). Cap history at 350 samples
    // so repeated edits must evict old snapshots instead of multiplying memory.
    buf.set_limits(200, 350);

    for _ in 0..20 {
        assert!(buf.delete_range(0, 1));
        assert!(buf.history_sample_count() <= 350);
    }
    while buf.undo() {
        assert!(buf.history_sample_count() <= 350);
    }
    while buf.redo() {
        assert!(buf.history_sample_count() <= 350);
    }

    // Recording/insertion cannot grow the buffer past `max_frames()`.
    let chunk = vec![vec![0.25; 500], vec![0.25; 500]];
    let end = buf.overwrite_at_raw(0, &chunk, 48_000);
    assert_eq!(end, buf.max_frames());
    assert_eq!(buf.frames(), 100);
    let inserted_end = buf.insert_at_raw(0, &chunk, 48_000);
    assert_eq!(inserted_end, 0);
    assert_eq!(buf.frames(), 100);
    let replaced_end = buf.replace_range(10, 20, &chunk, 48_000);
    assert_eq!(replaced_end, 20);
    assert_eq!(buf.frames(), 100);
}

#[test]
fn stop_recording_reports_error_when_final_tail_hits_sample_limit() {
    // MockBackend delivers 4800 stereo frames (9600 samples) when `stop` drains the tail.
    let backend = Arc::new(MockBackend::stereo(48_000, 4800, 0.5));
    let mut provider = AudioProvider::new(backend);
    provider.buffer.set_limits(200, 400);
    let events: Events = Arc::new(|_| {});
    let settings = from_json(&json!({ "recorders": ["recorder"], "folders": [] })).unwrap();
    let host = Handle::new("audio", Path::new("."), settings, events);
    provider.start(&host).unwrap();

    // Start recording and immediately stop without polling: all frames arrive in `stream.stop()`.
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "record" })).unwrap(),
    );
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "stop" })).unwrap(),
    );
    assert_eq!(provider.buffer.frames(), 100);
    assert_eq!(
        provider.error.as_deref(),
        Some("Recording reached maximum length")
    );
}

#[test]
fn preview_is_independent_of_selected_edits_and_live_capture() {
    let backend = Arc::new(MockBackend::stereo(48_000, 32, 0.5));
    let mut editor = AudioProvider::new(backend.clone());
    editor.buffer = AudioBuffer::from_channels(vec![vec![0.2; 80]], 48_000, BitDepth::Pcm16);
    assert!(editor.buffer.delete_range(0, 10));
    editor.selection = Some((4, 8));
    let revision = editor.buffer.revision();
    let wave = encode_wav(&[vec![0.6; 20]], 44_100, BitDepth::Pcm16).unwrap();
    let mut preview = PreviewPlayer::start(&*backend, &wave).unwrap();
    assert_eq!(preview.playhead_frame(), 10);
    assert_eq!(preview.finished(), Ok(false));
    assert_eq!(backend.stops.load(Ordering::Relaxed), 0);
    preview.pause();
    assert_eq!(backend.stops.load(Ordering::Relaxed), 1);
    preview.seek(&*backend, 4).unwrap();
    assert_eq!(preview.playhead_frame(), 4);
    assert_eq!(preview.finished(), Ok(false));
    preview.resume(&*backend).unwrap();
    assert_eq!(editor.selection, Some((4, 8)));
    assert_eq!(editor.buffer.revision(), revision);
    assert!(editor.buffer.is_edited() && editor.buffer.can_undo());
    editor.start_recording().unwrap();
    assert!(matches!(
        PreviewPlayer::start(&*backend, b"bad"),
        Err(PreviewError::Invalid)
    ));
    backend.play_done.store(true, Ordering::Relaxed);
    assert_eq!(preview.finished(), Ok(true));
    drop(preview);
    assert_eq!(backend.stops.load(Ordering::Relaxed), 2);
    assert!(matches!(editor.phase, Phase::Recording { .. }));
}

const STUDIO: &str = "audio-studio#shown";

fn studio(events: Events) -> (AudioProvider, Handle) {
    let settings = from_json(&json!({
        "recorders":[STUDIO], "picker_only":true, "stop_on_hide":true
    }))
    .unwrap();
    let host = Handle::new("audio", Path::new("."), settings, events);
    let mut provider = AudioProvider::new(Arc::new(MockBackend::stereo(48_000, 4800, 0.5)));
    provider.start(&host).unwrap();
    provider.receive(&host, STUDIO, "subscribe".into());
    (provider, host)
}

#[test]
fn picker_only_checks_sender_path_extension_and_single_use_before_writing() {
    let (mut provider, host) = studio(Arc::new(|_| {}));
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let source = root.join("Take.WAV");
    let target = root.join("Edit.wav");
    let neighbor = root.join("Another.wav");
    let wav = encode_wav(&[vec![0.25; 4800]], 48000, BitDepth::Pcm16).unwrap();
    fs::write(&source, &wav).unwrap();
    fs::write(&neighbor, &wav).unwrap();
    let open = |p: &mut AudioProvider, path: &Path| {
        p.receive(
            &host,
            STUDIO,
            from_json(&json!({"action":"open","path":path})).unwrap(),
        );
    };
    let save = |p: &mut AudioProvider, path: &Path| {
        p.receive(
            &host,
            STUDIO,
            from_json(&json!({"action":"save","path":path})).unwrap(),
        );
    };
    moonframe_providers::given::give("window-1#shown", &source);
    open(&mut provider, &source);
    assert_eq!(provider.error.as_deref(), Some(OPEN_FAILED));
    moonframe_providers::given::give(STUDIO, &source);
    open(&mut provider, &neighbor);
    assert_eq!(provider.error.as_deref(), Some(OPEN_FAILED));
    assert_eq!(provider.buffer.frames(), 0);
    open(&mut provider, &source);
    assert_eq!(provider.error, None);
    assert_eq!(provider.buffer.frames(), 4800);

    // Open confers no write access, even to the original.
    save(&mut provider, &source);
    assert_eq!(provider.error.as_deref(), Some(files::SAVE_FAILED));
    moonframe_providers::grant_save("window-1#shown", &target);
    save(&mut provider, &target);
    assert!(!target.exists());
    moonframe_providers::grant_save(STUDIO, &target);
    save(&mut provider, &neighbor);
    assert_eq!(provider.error.as_deref(), Some(files::SAVE_FAILED));
    save(&mut provider, &target);
    assert_eq!(provider.error, None);
    assert_eq!(fs::read(&target).unwrap(), wav);
    save(&mut provider, &target);
    assert_eq!(provider.error.as_deref(), Some(files::SAVE_FAILED));
    for name in ["no-extension", "wrong.txt", "trailing.wav "] {
        let path = root.join(name);
        moonframe_providers::grant_save(STUDIO, &path);
        save(&mut provider, &path);
        assert_eq!(provider.error.as_deref(), Some(files::SAVE_FAILED));
        assert!(!path.exists());
        assert!(!path.with_extension("wav").exists());
    }
    #[cfg(unix)]
    {
        let link = root.join("link.wav");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        moonframe_providers::grant_save(STUDIO, &link);
        save(&mut provider, &link);
        assert_eq!(provider.error.as_deref(), Some(files::SAVE_FAILED));
        open(&mut provider, &link);
        assert_eq!(provider.error.as_deref(), Some(OPEN_FAILED));
        assert!(link.is_symlink());
    }
}

#[test]
fn hidden_and_lost_sessions_stop_and_tick_only_in_an_active_window() {
    let events = Arc::new(Mutex::new(Vec::new()));
    let capture = events.clone();
    let (mut provider, host) = studio(Arc::new(move |event| lock(&capture).push(event)));
    assert!(!provider.needs_tick());
    assert!(provider.cached_inputs.is_empty());
    for from in [
        "window-1#shown",
        "window-1#shown/audio-studio#shown",
        "audio-studio",
        "audio-studio#tab",
        "audio-studio#shown/waveform-editor#wave",
    ] {
        for action in ["subscribe", "record"] {
            provider.receive(&host, from, action.into());
            assert!(!provider.needs_tick());
            assert_eq!(provider.session_owner.as_deref(), Some(STUDIO));
            assert!(
                matches!(lock(&events).last(),Some(Event::Sent {to,msg,..}) if to==from && to_json(msg)["ok"]==false)
            );
        }
    }
    provider.receive(&host, STUDIO, "record".into());
    assert!(provider.needs_tick());
    provider.last_visible = Instant::now() - Duration::from_millis(1500);
    provider.tick(&host);
    assert!(
        matches!(lock(&events).last(),Some(Event::Sent {to,msg,..}) if to==STUDIO && to_json(msg)["confirm_visible"]==true)
    );
    provider.receive(&host, STUDIO, "visible".into());
    provider.tick(&host);
    assert!(provider.needs_tick());
    provider.session_origin = Some(7).into();
    provider.receive(&host, STUDIO, "subscribe".into());
    provider.tick(&host);
    assert!(
        matches!(lock(&events).last(),Some(Event::Sent{origin:Some(7),to,msg,..}) if to==STUDIO && to_json(msg)["state"]=="recording")
    );
    let child = "audio-studio#shown/audio-studio-presence#screen";
    provider.receive(&host, child, "stop".into());
    assert!(provider.needs_tick(), "other window must not own transport");
    provider.session_origin = Origin::default();
    lock(&events).clear();
    provider.receive(&host, child, "stop".into());
    assert!(!provider.needs_tick());
    assert_eq!(provider.session_owner, None);
    assert!(
        !lock(&events)
            .iter()
            .any(|e| matches!(e, Event::Sent { .. }))
    );
    assert_eq!(provider.buffer.frames(), 4800);
    provider.receive(&host, STUDIO, "record".into());
    assert!(
        !provider.needs_tick(),
        "late message cannot restart capture"
    );
    provider.receive(&host, STUDIO, "subscribe".into());
    for action in ["play", "record"] {
        provider.receive(&host, STUDIO, action.into());
        assert!(provider.needs_tick());
        provider.last_visible = Instant::now() - Duration::from_secs(4);
        provider.tick(&host);
        assert!(!provider.needs_tick());
    }
}
