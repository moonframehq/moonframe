//! Hands-free listening on the default microphone, until each pause.
//!
//! The device callback only downmixes and passes samples on over a bounded
//! channel, dropping them when the worker falls behind, so it never waits.
//! A device failure goes apart from them, in a slot that never drops it.
//! The worker owns the stream, resamples, runs each 20 ms frame through the
//! [`Vad`], and reports levels and finished utterances.

use {
    crate::capture::{
        CaptureError, FRAME, PAUSE_FRAMES, RATE, Resampler, Vad, VadStep, loudness, rms,
    },
    cpal::{
        ErrorKind, FromSample, Sample, SampleFormat, SizedSample, StreamConfig,
        traits::{DeviceTrait, HostTrait, StreamTrait},
    },
    moonframe_voice_core::Wav,
    std::{
        sync::{
            Arc, Mutex, MutexGuard, OnceLock, PoisonError,
            atomic::{AtomicBool, Ordering},
            mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel},
        },
        thread::{self, ThreadId},
        time::{Duration, Instant},
    },
};

/// Device callbacks waiting for the worker; about two seconds at 10 ms.
const BACKLOG: usize = 200;
/// A level report every other frame: 25 a second.
const LEVEL_EVERY: usize = 2;
/// How long the worker waits for samples before looking at its controls.
const WAIT: Duration = Duration::from_millis(50);

/// How long a microphone may give exact zeros before it is said to.
pub const SILENCE: Duration = Duration::from_secs(3);

/// What the listener heard.
#[derive(Debug)]
pub enum Heard {
    /// The input level, from 0 (silence) to 1, about 25 times a second.
    Level(f32),
    /// Whether nothing at all came for [`SILENCE`] since it opened, then
    /// that something did. A microphone the system refused, or one switched
    /// off, gives exact zeros and no error.
    Silent(bool),
    /// Speech started: an utterance is under way.
    Speaking,
    /// A pause, or [`Listener::send_now`], after speech: what was said, at
    /// 16 kHz.
    Utterance(Wav),
    /// The microphone could not be opened or stopped working; the listener
    /// has ended.
    Failed(String),
}

struct Control {
    gate: Gate,
    /// Quiet frames that end an utterance.
    pause: usize,
    send_now: AtomicBool,
    finish: AtomicBool,
    finished: AtomicBool,
}

/// Lets events through until closed, and closing waits for one under way:
/// once [`close`](Self::close) returns, nothing more is delivered.
#[derive(Default)]
struct Gate {
    closed: AtomicBool,
    delivering: Mutex<()>,
    /// The thread delivering, which may close it from inside a delivery.
    worker: OnceLock<ThreadId>,
}

impl Gate {
    fn lock(&self) -> MutexGuard<'_, ()> {
        self.delivering
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Runs `deliver` unless closed, holding off a close until it is done.
    fn deliver(&self, deliver: impl FnOnce()) {
        let _delivering = self.lock();
        if !self.closed() {
            deliver();
        }
    }

    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        // From inside a delivery the lock is this thread's own: that
        // delivery is the last, as the flag is checked before each.
        if self.worker.get() != Some(&thread::current().id()) {
            drop(self.lock());
        }
    }
}

/// Listens until dropped or stopped. The stream closes on the worker
/// shortly after, and nothing is reported once `stop` returns: it waits for
/// an event being delivered to be done.
pub struct Listener {
    control: Arc<Control>,
}

impl Listener {
    /// Starts listening on the default microphone. `events` runs on the
    /// listener's thread: hand what it hears to the app's own and wake its
    /// window. Opening the device happens there too, so a missing device or
    /// a refused permission arrives as [`Heard::Failed`].
    pub fn start(events: impl Fn(Heard) + Send + 'static) -> Result<Self, CaptureError> {
        Self::start_with_pause(PAUSE_FRAMES, events)
    }

    /// Like [`start`](Self::start), an utterance ending after `pause` quiet
    /// frames of 20 ms rather than [`PAUSE_FRAMES`].
    pub fn start_with_pause(
        pause: usize,
        events: impl Fn(Heard) + Send + 'static,
    ) -> Result<Self, CaptureError> {
        let control = Arc::new(Control {
            gate: Gate::default(),
            pause,
            send_now: AtomicBool::new(false),
            finish: AtomicBool::new(false),
            finished: AtomicBool::new(false),
        });
        let worker = Arc::clone(&control);
        thread::Builder::new()
            .name("speech-listen".into())
            .spawn(move || {
                let _ = worker.gate.worker.set(thread::current().id());
                let report = |heard: Heard| worker.gate.deliver(|| events(heard));
                if let Err(error) = listen(&worker, &report) {
                    report(Heard::Failed(error.to_string()));
                }
                worker.finished.store(true, Ordering::Release);
            })?;
        Ok(Self { control })
    }

    /// Ends the utterance under way now, without waiting for a pause.
    pub fn send_now(&self) {
        self.control.send_now.store(true, Ordering::Release);
    }

    /// Flush the last audio and exit, even during detector warmup.
    #[cfg(feature = "talk")]
    pub(crate) fn finish(&self) {
        self.control.finish.store(true, Ordering::Release);
    }

    #[cfg(feature = "talk")]
    pub(crate) fn finished(&self) -> bool {
        self.control.finished.load(Ordering::Acquire)
    }

    /// Stops listening. Called from `events`, the event under way is the
    /// last; from elsewhere, it returns once no event is being delivered.
    pub fn stop(&self) {
        self.control.gate.close();
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The device's first failure, kept until the worker reads it.
type Failure = Arc<Mutex<Option<cpal::Error>>>;

fn listen(control: &Control, report: &dyn Fn(Heard)) -> Result<(), CaptureError> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or(CaptureError::NoDevice)?;
    let supported = device.default_input_config().map_err(|error| {
        CaptureError::Device(format!("Could not read the microphone's format: {error}"))
    })?;
    let config = supported.config();
    let (sender, input) = sync_channel(BACKLOG);
    let failure = Failure::default();
    let failed = Arc::clone(&failure);
    let stream = match supported.sample_format() {
        SampleFormat::F32 => open::<f32>(&device, &config, sender, failed),
        SampleFormat::F64 => open::<f64>(&device, &config, sender, failed),
        SampleFormat::I8 => open::<i8>(&device, &config, sender, failed),
        SampleFormat::I16 => open::<i16>(&device, &config, sender, failed),
        SampleFormat::I32 => open::<i32>(&device, &config, sender, failed),
        SampleFormat::U8 => open::<u8>(&device, &config, sender, failed),
        SampleFormat::U16 => open::<u16>(&device, &config, sender, failed),
        SampleFormat::U32 => open::<u32>(&device, &config, sender, failed),
        other => {
            return Err(CaptureError::Device(format!(
                "The microphone's format {other} isn't supported"
            )));
        },
    }?;
    stream.play().map_err(|error| {
        CaptureError::Device(format!("Could not start the microphone: {error}"))
    })?;
    run(
        control,
        &input,
        &failure,
        config.sample_rate,
        report,
        || drop(stream),
    )
}

fn open<T>(
    device: &cpal::Device,
    config: &StreamConfig,
    sender: SyncSender<Vec<f32>>,
    failure: Failure,
) -> Result<cpal::Stream, CaptureError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels).max(1);
    device
        .build_input_stream::<T, _, _>(
            *config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                // A full channel means the worker is behind: drop this block
                // rather than wait on the audio thread.
                if let Err(TrySendError::Full(_)) = sender.try_send(downmix(data, channels)) {
                    tracing::trace!(target: "moonframe::speech", "listener dropped a block");
                }
            },
            move |error: cpal::Error| {
                if !passing(error.kind()) {
                    let mut slot = failure.lock().unwrap_or_else(PoisonError::into_inner);
                    slot.get_or_insert(error);
                }
            },
            None,
        )
        .map_err(|error| CaptureError::Device(format!("Could not open the microphone: {error}")))
}

/// Whether a stream goes on after an error of this kind: a glitch, another
/// device it already moved to, or no real-time priority.
pub(crate) fn passing(kind: ErrorKind) -> bool {
    matches!(
        kind,
        ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied | ErrorKind::Xrun
    )
}

fn downmix<T>(data: &[T], channels: usize) -> Vec<f32>
where
    T: Sample,
    f32: FromSample<T>,
{
    data.chunks(channels)
        .map(|frame| {
            frame
                .iter()
                .map(|sample| sample.to_sample::<f32>())
                .sum::<f32>()
                / frame.len() as f32
        })
        .collect()
}

/// Watches for the first sound of a microphone just opened.
struct Silence {
    since: Instant,
    sound: bool,
    told: bool,
}

impl Silence {
    fn new(since: Instant) -> Self {
        Self {
            since,
            sound: false,
            told: false,
        }
    }

    /// What to report, once these samples came at `now`.
    fn hears(&mut self, samples: &[f32], now: Instant) -> Option<bool> {
        if self.sound {
            return None;
        }
        if samples.iter().any(|sample| *sample != 0.0) {
            self.sound = true;
            return self.told.then_some(false);
        }
        if self.told || now.duration_since(self.since) < SILENCE {
            return None;
        }
        self.told = true;
        Some(true)
    }
}

fn run(
    control: &Control,
    input: &Receiver<Vec<f32>>,
    failure: &Failure,
    rate: u32,
    report: &dyn Fn(Heard),
    close: impl FnOnce(),
) -> Result<(), CaptureError> {
    let mut close = Some(close);
    let mut resampler =
        Resampler::new(rate, RATE).map_err(|error| CaptureError::Device(error.to_string()))?;
    let mut vad = Vad::with_pause(control.pause);
    let mut pending: Vec<f32> = Vec::new();
    let mut frames = 0usize;
    let mut level = 0f32;
    let mut silence = Silence::new(Instant::now());
    let send = |samples: Vec<f32>| report(Heard::Utterance(Wav::from_f32(RATE, &samples)));
    while !control.gate.closed() {
        let failed = failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(error) = failed {
            return Err(CaptureError::Device(format!(
                "The microphone stopped: {error}"
            )));
        }
        let samples = if control.finish.load(Ordering::Acquire) {
            // Stop the stream on this worker first so the last callback
            // can finish. Drain its queued blocks before flushing the VAD.
            if let Some(stop) = close.take() {
                stop();
            }
            let Ok(samples) = input.try_recv() else {
                if let Some(samples) = vad.end_now() {
                    send(samples);
                }
                return Ok(());
            };
            samples
        } else {
            if control.send_now.swap(false, Ordering::AcqRel)
                && let Some(samples) = vad.end_now()
            {
                send(samples);
            }
            match input.recv_timeout(WAIT) {
                Ok(samples) => samples,
                Err(RecvTimeoutError::Timeout) => Vec::new(),
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        };
        if let Some(silent) = silence.hears(&samples, Instant::now()) {
            report(Heard::Silent(silent));
        }
        resampler.push(&samples, &mut pending);
        let whole = pending.len() / FRAME * FRAME;
        for frame in pending[..whole].as_chunks::<FRAME>().0 {
            let frame_level = rms(frame);
            level = level.max(frame_level);
            frames += 1;
            if frames.is_multiple_of(LEVEL_EVERY) {
                report(Heard::Level(loudness(level)));
                level = 0.0;
            }
            match vad.frame(frame, frame_level) {
                Some(VadStep::Speaking) => report(Heard::Speaking),
                Some(VadStep::Ended(samples)) => send(samples),
                None => {},
            }
        }
        pending.drain(..whole);
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::capture::listen::{ErrorKind, Gate, SILENCE, Silence, passing},
        std::{
            sync::{
                Arc,
                atomic::{AtomicUsize, Ordering},
                mpsc,
            },
            thread,
            time::{Duration, Instant},
        },
    };

    #[test]
    fn finish_drains_a_short_recording_before_speaking_is_announced() {
        use crate::capture::listen::{
            Control, FRAME, Failure, Heard, Listener, PAUSE_FRAMES, RATE, run,
        };
        let listener = Listener {
            control: Arc::new(Control {
                gate: Gate::default(),
                pause: PAUSE_FRAMES,
                send_now: false.into(),
                finish: false.into(),
                finished: false.into(),
            }),
        };
        let (tx, rx) = mpsc::sync_channel(2);
        tx.send(vec![0.; FRAME * 2]).unwrap();
        listener.control.finish.store(true, Ordering::Release);
        let (events, received) = mpsc::channel();
        run(
            &listener.control,
            &rx,
            &Failure::default(),
            RATE,
            &|event| {
                events.send(event).unwrap();
            },
            // The last callback is still in flight when release arrives.
            move || tx.send(vec![0.2; FRAME * 18]).unwrap(),
        )
        .unwrap();
        let mut audio = received
            .try_iter()
            .filter(|event| !matches!(event, Heard::Level(_)));
        let Some(Heard::Utterance(wav)) = audio.next() else {
            panic!("expected the warmup audio without a Speaking event")
        };
        assert_eq!(wav.samples.len(), FRAME * 20);
        assert!(audio.next().is_none());
    }

    #[test]
    fn only_a_stream_that_ended_is_a_failure() {
        for kind in [
            ErrorKind::DeviceChanged,
            ErrorKind::RealtimeDenied,
            ErrorKind::Xrun,
        ] {
            assert!(passing(kind), "{kind:?}");
        }
        for kind in [ErrorKind::DeviceNotAvailable, ErrorKind::StreamInvalidated] {
            assert!(!passing(kind), "{kind:?}");
        }
    }

    #[test]
    fn a_microphone_that_gives_nothing_is_told_once_and_taken_back() {
        let start = Instant::now();
        let mut refused = Silence::new(start);
        assert_eq!(refused.hears(&[0.0; 480], start), None);
        assert_eq!(refused.hears(&[], start + SILENCE), Some(true));
        assert_eq!(refused.hears(&[0.0; 480], start + SILENCE * 2), None);
        // The user allowed it meanwhile.
        assert_eq!(
            refused.hears(&[0.0, 1e-6], start + SILENCE * 3),
            Some(false)
        );
        // A gate that closes between words is no refusal.
        assert_eq!(refused.hears(&[0.0; 480], start + SILENCE * 9), None);
        let mut quiet = Silence::new(start);
        assert_eq!(quiet.hears(&[1e-6], start), None);
        assert_eq!(quiet.hears(&[0.0], start + SILENCE), None);
    }

    #[test]
    fn closing_waits_for_a_delivery_and_lets_none_after() {
        let gate = Arc::new(Gate::default());
        let delivered = Arc::new(AtomicUsize::new(0));
        let (started, delivering) = mpsc::channel();
        let worker = {
            let (gate, delivered) = (Arc::clone(&gate), Arc::clone(&delivered));
            thread::spawn(move || {
                gate.deliver(|| {
                    started.send(()).unwrap();
                    thread::sleep(Duration::from_millis(100));
                    delivered.fetch_add(1, Ordering::SeqCst);
                });
                gate.deliver(|| {
                    delivered.fetch_add(1, Ordering::SeqCst);
                });
            })
        };
        delivering.recv().unwrap();
        gate.close();
        // The slow delivery finished before close returned.
        assert_eq!(delivered.load(Ordering::SeqCst), 1);
        worker.join().unwrap();
        assert_eq!(delivered.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn closing_from_inside_a_delivery_does_not_wait_on_itself() {
        let gate = Gate::default();
        gate.worker.set(thread::current().id()).unwrap();
        let mut calls = 0;
        gate.deliver(|| {
            calls += 1;
            gate.close();
        });
        gate.deliver(|| calls += 1);
        assert_eq!(calls, 1);
        assert!(gate.closed());
    }
}
