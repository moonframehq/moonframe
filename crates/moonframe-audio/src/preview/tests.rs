//! A fake sink that keeps the samples it is asked to play and counts the
//! streams still open, so a leaked or replayed stream fails a test.
#![allow(clippy::unwrap_used)]

use {
    super::{PreviewError, PreviewPlayer},
    crate::{
        AudioBackend, BitDepth, CaptureStream, DeviceInfo, PlaybackStream, encode_wav,
        files::MAX_WAV_OPEN_BYTES,
    },
    std::sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

const RATE: u32 = 44_100;

#[derive(Default)]
struct Shared {
    open: AtomicUsize,
    playhead: AtomicUsize,
    done: AtomicBool,
    lost: AtomicBool,
}

#[derive(Default)]
struct Sink {
    shared: Arc<Shared>,
    played: Mutex<Vec<Vec<Vec<f32>>>>,
    refuse: AtomicBool,
}

struct SinkStream(Arc<Shared>);

impl Drop for SinkStream {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::Relaxed);
    }
}

impl PlaybackStream for SinkStream {
    fn playhead_frame(&self) -> usize {
        self.0.playhead.load(Ordering::Relaxed)
    }

    fn levels(&self) -> Vec<f32> {
        Vec::new()
    }

    fn set_looping(&self, _looping: bool) {}

    fn finished(&self) -> bool {
        self.0.done.load(Ordering::Relaxed)
    }

    fn problem(&self) -> Option<String> {
        self.0
            .lost
            .load(Ordering::Relaxed)
            .then(|| "Speaker unplugged".into())
    }

    fn stop(self: Box<Self>) {}
}

impl AudioBackend for Sink {
    fn list_inputs(&self) -> Vec<DeviceInfo> {
        Vec::new()
    }

    fn start_record(&self, _device_id: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
        Err("A preview must never record".into())
    }

    fn start_play(
        &self,
        channels: Vec<Vec<f32>>,
        sample_rate: u32,
        start_frame: usize,
        end_frame: usize,
        looping: bool,
    ) -> Result<Box<dyn PlaybackStream>, String> {
        assert_eq!(sample_rate, RATE);
        assert!(!looping);
        if self.refuse.load(Ordering::Relaxed) {
            return Err("No output device".into());
        }
        let heard = channels
            .iter()
            .map(|channel| channel[start_frame..end_frame].to_vec())
            .collect();
        self.played.lock().unwrap().push(heard);
        self.shared.playhead.store(start_frame, Ordering::Relaxed);
        self.shared.open.fetch_add(1, Ordering::Relaxed);
        Ok(Box::new(SinkStream(Arc::clone(&self.shared))))
    }
}

impl Sink {
    fn open(&self) -> usize {
        self.shared.open.load(Ordering::Relaxed)
    }

    fn played(&self) -> Vec<Vec<Vec<f32>>> {
        self.played.lock().unwrap().clone()
    }

    fn advance_to(&self, frame: usize) {
        self.shared.playhead.store(frame, Ordering::Relaxed);
    }
}

/// Two different channels of ten frames, exact in 32-bit float.
fn samples() -> Vec<Vec<f32>> {
    let left: Vec<f32> = (0..10u8).map(|i| f32::from(i) / 16.0).collect();
    let right = left.iter().map(|sample| -sample).collect();
    vec![left, right]
}

fn wav() -> Vec<u8> {
    encode_wav(&samples(), RATE, BitDepth::Float32).unwrap()
}

fn tail(from: usize) -> Vec<Vec<f32>> {
    samples()
        .iter()
        .map(|channel| channel[from..].to_vec())
        .collect()
}

#[test]
fn pause_releases_the_device_and_resume_plays_only_the_rest() {
    let sink = Sink::default();
    let mut player = PreviewPlayer::start(&sink, &wav()).unwrap();
    assert_eq!(sink.played(), [samples()]);
    assert_eq!(
        (
            player.total_frames(),
            player.sample_rate(),
            player.is_playing()
        ),
        (10, RATE, true)
    );

    sink.advance_to(4);
    player.pause();
    assert_eq!(
        (sink.open(), player.playhead_frame(), player.is_playing()),
        (0, 4, false)
    );
    assert_eq!(player.finished(), Ok(false));

    player.resume(&sink).unwrap();
    // Already playing: no second stream.
    player.resume(&sink).unwrap();
    assert_eq!(sink.played(), [samples(), tail(4)]);
    assert_eq!(sink.open(), 1);
}

#[test]
fn seek_replaces_the_stream_and_stays_silent_while_paused() {
    let sink = Sink::default();
    let mut player = PreviewPlayer::start(&sink, &wav()).unwrap();
    player.seek(&sink, 7).unwrap();
    assert_eq!(sink.played(), [samples(), tail(7)]);
    assert_eq!(sink.open(), 1);

    player.pause();
    player.seek(&sink, 2).unwrap();
    assert_eq!((sink.open(), player.playhead_frame()), (0, 2));
    assert_eq!(sink.played().len(), 2);

    // Past the end is the end, and there is nothing left to play.
    player.seek(&sink, usize::MAX).unwrap();
    player.resume(&sink).unwrap();
    assert_eq!((sink.open(), player.playhead_frame()), (0, 10));
    assert_eq!(player.finished(), Ok(true));
}

#[test]
fn stop_and_drop_release_the_device() {
    let sink = Sink::default();
    let player = PreviewPlayer::start(&sink, &wav()).unwrap();
    assert_eq!(sink.open(), 1);
    player.stop();
    assert_eq!(sink.open(), 0);

    let player = PreviewPlayer::start(&sink, &wav()).unwrap();
    assert_eq!(sink.open(), 1);
    drop(player);
    assert_eq!(sink.open(), 0);
}

#[test]
fn device_failures_are_reported_without_detail_and_can_be_retried() {
    let sink = Sink::default();
    let mut player = PreviewPlayer::start(&sink, &wav()).unwrap();
    sink.shared.lost.store(true, Ordering::Relaxed);
    sink.shared.done.store(true, Ordering::Relaxed);
    // A lost device is a failure even if the stream also says it ended.
    assert_eq!(player.finished(), Err(PreviewError::Device));
    sink.shared.lost.store(false, Ordering::Relaxed);

    sink.advance_to(3);
    sink.refuse.store(true, Ordering::Relaxed);
    assert_eq!(player.seek(&sink, 5), Err(PreviewError::Device));
    assert_eq!((sink.open(), player.playhead_frame()), (0, 5));
    sink.refuse.store(false, Ordering::Relaxed);
    player.resume(&sink).unwrap();
    assert_eq!(sink.played().last(), Some(&tail(5)));
}

#[test]
fn refused_input_never_reaches_the_device() {
    let sink = Sink::default();
    let empty = encode_wav(&[Vec::new()], RATE, BitDepth::Pcm16).unwrap_or_default();
    for bytes in [b"bad".as_slice(), &wav()[..20], &empty] {
        assert_eq!(
            PreviewPlayer::start(&sink, bytes).err(),
            Some(PreviewError::Invalid)
        );
    }
    // Zeroed pages are never touched, so this costs no memory.
    let huge = vec![0; usize::try_from(MAX_WAV_OPEN_BYTES).unwrap() + 1];
    assert_eq!(
        PreviewPlayer::start(&sink, &huge).err(),
        Some(PreviewError::TooLarge)
    );
    assert!(sink.played().is_empty());

    sink.refuse.store(true, Ordering::Relaxed);
    assert_eq!(
        PreviewPlayer::start(&sink, &wav()).err(),
        Some(PreviewError::Device)
    );
}
