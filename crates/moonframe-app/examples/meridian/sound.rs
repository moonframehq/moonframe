//! In-memory field studies. Synthesis and device work run on the native provider thread.
use {
    super::{Data, number},
    moonframe_audio::{AudioBackend, PlaybackStream, SystemBackend},
    moonframe_desktop::{LocalValue, TransportCommand},
    std::f32::consts::TAU,
};

pub(super) const NAMES: &[&str] = &["Breakwater", "Gulls", "Undertow"];
pub(super) const RATE: usize = 48000;
const SECONDS: usize = 16;
pub(super) const DURATION_MS: usize = SECONDS * 1000;
pub(super) const FRAMES_PER_MS: usize = RATE / 1000;
pub(super) const END: usize = RATE * SECONDS;

#[derive(Default)]
pub(super) struct Deck {
    track: i32,
    position: usize,
    loaded: Option<Vec<f32>>,
    #[cfg(test)]
    backend: Option<Box<dyn AudioBackend>>,
    stream: Option<Box<dyn PlaybackStream>>,
    failed: bool,
}

pub(super) fn samples(track: i32) -> Vec<f32> {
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
    pub(super) fn track(&self) -> usize {
        self.track as usize
    }

    pub(super) fn load(&mut self, track: i32, samples: Vec<f32>) {
        self.stop();
        self.position = 0;
        self.failed = false;
        self.track = track;
        self.loaded = Some(samples);
    }

    pub(super) fn playing(&self) -> bool {
        self.stream.is_some()
    }

    pub(super) fn poll(&mut self) -> bool {
        let display = |deck: &Self| (deck.position / FRAMES_PER_MS, deck.failed, deck.playing());
        let before = display(self);
        if let Some(stream) = &self.stream {
            self.position = stream.playhead_frame().min(END);
            self.failed = stream.problem().is_some();
            if self.failed || stream.finished() {
                self.stop();
            }
        }
        before != display(self)
    }

    fn stop(&mut self) {
        if let Some(stream) = self.stream.take() {
            stream.stop();
        }
    }

    pub(super) fn select(&mut self, track: usize) {
        self.loaded = None;
        self.track = track as i32;
        self.transport(TransportCommand::Stop);
    }

    pub(super) fn command(&mut self, m: &Data) {
        use TransportCommand::*;
        let command = match m.get("op").and_then(Data::as_str) {
            Some("track") => {
                self.select(number(m, "track").clamp(1, NAMES.len() as i32) as usize - 1);
                return;
            },
            Some("seek") => Seek {
                frame: number(m, "ms").max(0) as u64 * FRAMES_PER_MS as u64,
            },
            Some("stop") => Stop,
            Some("toggle") if self.playing() => Pause,
            Some("toggle") => Resume,
            _ => return,
        };
        self.transport(command);
    }

    pub(super) fn transport(&mut self, command: TransportCommand) {
        use TransportCommand::*;
        self.poll();
        let play = match command {
            Pause => false,
            Resume if self.playing() => return,
            Resume => true,
            Seek { frame } => {
                self.position = (frame as usize).min(END - 1);
                self.playing()
            },
            Stop => {
                self.position = 0;
                false
            },
        };
        self.stop();
        self.failed = false;
        if play {
            if self.position >= END {
                self.position = 0;
            }
            let backend: &dyn AudioBackend = &SystemBackend;
            #[cfg(test)]
            let backend = self.backend.as_deref().unwrap_or(backend);
            self.stream = backend
                .start_play(
                    vec![self.loaded.clone().unwrap_or_else(|| samples(self.track))],
                    RATE as u32,
                    self.position,
                    END,
                    false,
                )
                .ok();
            self.failed = self.stream.is_none();
        }
    }

    pub(super) fn projection(&self) -> impl Iterator<Item = (&'static str, LocalValue)> {
        use LocalValue::{Bool, Text, Unsigned};
        [
            ("track", Unsigned(self.track as u64 + 1)),
            ("name", Text(NAMES[self.track()].into())),
            ("ms", Unsigned((self.position / FRAMES_PER_MS) as u64)),
            ("duration", Unsigned(DURATION_MS as u64)),
            ("playing", Bool(self.playing())),
            ("failed", Bool(self.failed)),
        ]
        .into_iter()
    }

    pub(super) fn snapshot(&self) -> Data {
        Data::map(self.projection().map(|(key, value)| (key, scalar(&value))))
    }
}

pub(super) fn scalar(value: &LocalValue) -> Data {
    match value {
        LocalValue::Bool(b) => Data::from(*b),
        LocalValue::Unsigned(n) => Data::Integer(*n as i64),
        LocalValue::Text(s) => Data::from(s.clone()),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use {
        super::{super::int, *},
        moonframe_audio::{CaptureStream, DeviceInfo},
        std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    #[derive(Clone, Default)]
    struct Output(Arc<AtomicUsize>, Arc<AtomicUsize>, Arc<AtomicUsize>);

    pub(in super::super) fn starts(deck: &mut Deck) -> impl Fn() -> usize + use<> {
        let output = Output::default();
        deck.backend = Some(Box::new(output.clone()));
        move || output.2.load(Ordering::Relaxed)
    }

    pub(in super::super) fn imported(deck: &Deck) -> Option<&[f32]> {
        deck.loaded.as_deref()
    }

    pub(in super::super) fn fake_output(deck: &mut Deck) -> impl Fn(usize) + use<> {
        let (advance, _) = tracked_output(deck);
        advance
    }

    pub(in super::super) fn tracked_output(
        deck: &mut Deck,
    ) -> (impl Fn(usize) + use<>, impl Fn() -> usize + use<>) {
        let output = Output::default();
        deck.backend = Some(Box::new(output.clone()));
        (
            move |ms| output.0.store(ms * FRAMES_PER_MS, Ordering::Relaxed),
            move || output.1.load(Ordering::Relaxed),
        )
    }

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
            self.2.fetch_add(1, Ordering::Relaxed);
            self.0.store(start, Ordering::Relaxed);
            Ok(Box::new(self.clone()))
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

        fn stop(self: Box<Self>) {
            self.1.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn shelf_audio_reaches_the_real_deck_and_uses_fresh_commands()
    -> Result<(), moonframe_desktop::Error> {
        use super::super::{Desk, ShelfItemId};
        let mut desk = Desk::new();
        let tray = desk
            .tray
            .as_ref()
            .ok_or(moonframe_desktop::Error::Unavailable)?;
        tray.stage(1)?;
        tray.stage(1)?;
        let Data::List(items) = tray.snapshot() else {
            panic!("missing shelf")
        };
        let [item] = &items[..] else {
            panic!("duplicate recording")
        };
        let id = ShelfItemId::new(
            item.get("item")
                .and_then(Data::as_str)
                .ok_or(moonframe_desktop::Error::Invalid)?,
        )?;
        tray.load(&id, &mut desk.sound)?;
        assert!(
            desk.sound
                .loaded
                .as_ref()
                .is_some_and(|pcm| *pcm == samples(1))
        );
        assert!(!desk.sound.playing());
        desk.sound.backend = Some(Box::new(Output::default()));
        desk.event(&Data::map([
            ("action", "pin".into()),
            ("studio", desk.studio().into()),
        ]));
        let message = |desk: &Desk, op: &str| {
            let projection = desk.snapshot();
            let field = |name| {
                projection
                    .get("tool")
                    .and_then(|t| t.get(name))
                    .cloned()
                    .unwrap_or(Data::Nil)
            };
            Data::map([
                ("action", "transport".into()),
                ("studio", desk.studio().into()),
                ("op", op.into()),
                ("mount", field("mount")),
                ("version", field("version")),
                ("seq", field("seq")),
            ])
        };
        let resume = message(&desk, "resume");
        assert!(desk.event(&resume));
        assert!(desk.sound.playing());
        assert!(desk.event(&message(&desk, "pause")));
        assert!(!desk.sound.playing());
        assert!(!desk.event(&resume));
        assert!(!desk.sound.playing());
        Ok(())
    }

    #[test]
    fn hidden_progress_is_silent_and_closing_the_view_keeps_audio() {
        use super::super::{Desk, Native, WindowId};
        let mut desk = Desk::new();
        let output = Output::default();
        desk.sound.backend = Some(Box::new(output.clone()));
        let studio = Data::from(desk.studio());
        let action = |name: &str| Data::map([("action", name.into()), ("studio", studio.clone())]);
        desk.event(&action("pin"));
        desk.layout.focus(WindowId(3));
        desk.sound.transport(TransportCommand::Resume);
        output.0.store(4800, Ordering::Relaxed);
        assert!(desk.poll());
        assert!(!desk.poll());
        desk.event(&action("collapse"));
        output.0.store(9600, Ordering::Relaxed);
        assert!(!desk.poll());
        desk.event(&action("collapse"));
        assert_eq!(
            desk.snapshot()
                .get("tool")
                .and_then(|t| t.get("sound"))
                .and_then(|s| s.get("ms")),
            Some(&int(200))
        );
        desk.event(&action("close"));
        assert!(desk.needs_tick());
        assert_eq!(desk.layout.focused(), Some(WindowId(3)));
        output.0.store(END, Ordering::Relaxed);
        assert!(!desk.poll());
        assert!(!desk.needs_tick());
    }

    #[test]
    fn pause_resume_seek_and_finish_without_a_device() {
        let output = Output::default();
        let mut deck = Deck::default();
        deck.backend = Some(Box::new(output.clone()));
        let toggle = Data::map([("op", "toggle".into())]);
        deck.command(&toggle);
        assert!(deck.playing());
        output.0.store(1234, Ordering::Relaxed);
        deck.command(&toggle);
        assert!(!deck.playing());
        deck.command(&toggle);
        assert_eq!(output.playhead_frame(), 1234);
        deck.command(&Data::map([("op", "seek".into()), ("ms", int(6300))]));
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
