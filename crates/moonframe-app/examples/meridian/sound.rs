//! In-memory field studies. Synthesis and device work run on the native provider thread.
use {
    super::{Data, int, number},
    moonframe_audio::{AudioBackend, PlaybackStream, SystemBackend},
    std::f32::consts::TAU,
};

const RATE: usize = 48000;
const SECONDS: usize = 16;
const END: usize = RATE * SECONDS;

#[derive(Default)]
pub(super) struct Deck {
    track: i32,
    position: usize,
    stream: Option<Box<dyn PlaybackStream>>,
    failed: bool,
}

fn samples(track: i32) -> Vec<f32> {
    let mut noise = 7u32;
    let mut low = 0.;
    let pitch = [110., 146.83, 164.81][track as usize];
    (0..END)
        .map(|i| {
            let t = i as f32 / RATE as f32;
            noise = noise.wrapping_mul(1664525).wrapping_add(1013904223);
            low += 0.09 * (noise as f32 / u32::MAX as f32 - 0.5 - low);
            let tide = 0.55 + 0.38 * (TAU * t * (0.19 + track as f32 * 0.06)).sin();
            let chord = (TAU * t * pitch).sin() + 0.55 * (TAU * t * pitch * 1.502).sin();
            let fade = (t.min(SECONDS as f32 - t) * 4.).min(1.);
            fade * tide * (low * 0.65 + chord * 0.052)
        })
        .collect()
}

impl Deck {
    pub(super) fn playing(&self) -> bool {
        self.stream.is_some()
    }

    pub(super) fn poll(&mut self) {
        if let Some(stream) = &self.stream {
            self.position = stream.playhead_frame().min(END);
            self.failed = stream.problem().is_some();
            if self.failed || stream.finished() {
                self.stop();
            }
        }
    }

    fn stop(&mut self) {
        if let Some(stream) = self.stream.take() {
            stream.stop();
        }
    }

    pub(super) fn command(&mut self, m: &Data) {
        self.command_on(m, &SystemBackend);
    }

    fn command_on(&mut self, m: &Data, backend: &dyn AudioBackend) {
        self.poll();
        let playing = self.playing();
        let play = match m.get("op").and_then(Data::as_str) {
            Some("track") => {
                self.track = number(m, "track").clamp(1, 3) - 1;
                self.position = 0;
                false
            },
            Some("seek") => {
                self.position = (number(m, "ms").max(0) as usize * 48).min(END - 1);
                playing
            },
            Some("stop") => {
                self.position = 0;
                false
            },
            Some("toggle") => !playing,
            _ => return,
        };
        self.stop();
        self.failed = false;
        if play {
            if self.position >= END {
                self.position = 0;
            }
            self.stream = backend
                .start_play(
                    vec![samples(self.track)],
                    RATE as u32,
                    self.position,
                    END,
                    false,
                )
                .ok();
            self.failed = self.stream.is_none();
        }
    }

    pub(super) fn snapshot(&self) -> Data {
        Data::map([
            ("track", int(self.track + 1)),
            ("ms", int((self.position / 48) as i32)),
            ("playing", self.playing().into()),
            ("failed", self.failed.into()),
        ])
    }
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        moonframe_audio::{CaptureStream, DeviceInfo},
        std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    #[derive(Default)]
    struct Output(Arc<AtomicUsize>);

    impl AudioBackend for Output {
        fn list_inputs(&self) -> Vec<DeviceInfo> {
            Vec::new()
        }

        fn start_record(&self, _: Option<&str>) -> Result<Box<dyn CaptureStream>, String> {
            Err("output only".into())
        }

        fn start_play(
            &self,
            channels: Vec<Vec<f32>>,
            rate: u32,
            start: usize,
            end: usize,
            looping: bool,
        ) -> Result<Box<dyn PlaybackStream>, String> {
            assert_eq!(rate, RATE as u32);
            assert!(!looping && start < end);
            assert_eq!(channels[0].len(), end);
            assert!(channels[0].iter().any(|s| s.abs() > 0.1));
            self.0.store(start, Ordering::Relaxed);
            Ok(Box::new(Self(self.0.clone())))
        }
    }

    impl PlaybackStream for Output {
        fn playhead_frame(&self) -> usize {
            self.0.load(Ordering::Relaxed)
        }

        fn levels(&self) -> Vec<f32> {
            Vec::new()
        }

        fn set_looping(&self, _: bool) {}

        fn finished(&self) -> bool {
            self.playhead_frame() == END
        }

        fn problem(&self) -> Option<String> {
            None
        }

        fn stop(self: Box<Self>) {}
    }

    #[test]
    fn pause_resume_seek_and_finish_without_a_device() {
        let output = Output::default();
        let mut deck = Deck::default();
        let toggle = Data::map([("op", "toggle".into())]);
        deck.command_on(&toggle, &output);
        assert!(deck.playing());
        output.0.store(1234, Ordering::Relaxed);
        deck.command_on(&toggle, &output);
        assert!(!deck.playing());
        deck.command_on(&toggle, &output);
        assert_eq!(output.playhead_frame(), 1234);
        deck.command_on(
            &Data::map([("op", "seek".into()), ("ms", int(6300))]),
            &output,
        );
        assert_eq!(output.playhead_frame(), 6300 * 48);
        output.0.store(END, Ordering::Relaxed);
        deck.poll();
        assert!(!deck.playing());
    }
}

impl Drop for Deck {
    fn drop(&mut self) {
        self.stop();
    }
}
