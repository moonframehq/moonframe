use {
    super::*,
    moonframe_providers::{Event, Events, from_json},
    serde_json::json,
    std::sync::atomic::AtomicBool,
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
    frame: usize,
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

    fn finished(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }

    fn problem(&self) -> Option<String> {
        None
    }

    fn stop(self: Box<Self>) {}
}

struct MockBackend {
    take: Mutex<Vec<Vec<f32>>>,
    rate: u32,
    devices: Vec<DeviceInfo>,
    play_done: Arc<AtomicBool>,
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
        _looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        let mid = start_frame + (end_frame - start_frame) / 2;
        Ok(Box::new(MockPlayback {
            frame: mid,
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
fn buffer_edit_punch_in_crop_delete_and_undo_redo() {
    let mut buf = AudioBuffer::empty(1000, 2);
    let initial = vec![vec![0.5; 1000], vec![-0.5; 1000]];
    buf.push_undo();
    let end = buf.overwrite_at(0, &initial, 1000);
    assert_eq!(end, 1000);
    assert_eq!(buf.frames(), 1000);
    assert!(buf.edited);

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
fn provider_record_play_undo_save_and_gate() {
    let backend = Arc::new(MockBackend::stereo(48_000, 4800, 0.7));
    let mut provider = AudioProvider::new(backend);
    let events_seen = Arc::new(Mutex::new(Vec::new()));
    let events: Events = {
        let seen = Arc::clone(&events_seen);
        Arc::new(move |event| lock(&seen).push(event))
    };
    let settings = from_json(&json!({ "recorders": ["recorder"] })).unwrap();
    let host = Handle::new("audio", Path::new("."), settings, events);

    provider.start(&host).unwrap();

    // Unlisted mod is refused.
    provider.receive(
        &host,
        "untrusted",
        from_json(&json!({ "action": "record" })).unwrap(),
    );
    assert!(matches!(
        lock(&events_seen).last(),
        Some(Event::Sent { to, msg, .. })
            if to == "untrusted" && to_json(msg)["ok"] == false
    ));

    // Trusted mod records, polls, stops, plays, stops (playhead returns to start), saves & reopens.
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "record" })).unwrap(),
    );
    provider.tick(&host);
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "stop" })).unwrap(),
    );
    assert_eq!(provider.buffer.frames(), 4800);
    assert!(provider.buffer.can_undo());

    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "return-to-start" })).unwrap(),
    );
    assert_eq!(provider.playhead_frame, 0);

    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "play" })).unwrap(),
    );
    provider.tick(&host);
    assert!(provider.playhead_frame > 0);
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "stop" })).unwrap(),
    );
    // Audition behavior: stopping playback returns playhead to where playback started.
    assert_eq!(provider.playhead_frame, 0);

    // Save as 32-bit float WAV and reload it.
    let dir = tempfile::tempdir().unwrap();
    let wav_path = dir.path().join("take.wav");
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "set-bit-depth", "depth": "32-bit float" })).unwrap(),
    );
    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "save", "path": wav_path.to_string_lossy() })).unwrap(),
    );
    assert!(wav_path.exists());
    assert!(!provider.buffer.edited);

    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "clear" })).unwrap(),
    );
    assert_eq!(provider.buffer.frames(), 0);

    provider.receive(
        &host,
        "recorder",
        from_json(&json!({ "action": "open", "path": wav_path.to_string_lossy() })).unwrap(),
    );
    assert_eq!(provider.buffer.frames(), 4800);
    assert_eq!(provider.buffer.depth, BitDepth::Float32);
}
