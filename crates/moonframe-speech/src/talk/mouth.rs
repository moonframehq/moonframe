//! Reads pieces of text aloud in order, one worker for a conversation: the
//! next piece is made while the one before plays, so there is no gap, and
//! [`Mouth::stop`] is silence at once.

use {
    crate::{
        Cancel,
        talk::{
            player::Output,
            voices::{Manner, Speak},
        },
    },
    std::{
        collections::VecDeque,
        sync::{Arc, Condvar, Mutex, PoisonError},
        thread,
        time::Duration,
    },
};

/// Seconds of sound made ahead of what plays.
const AHEAD: f32 = 12.0;
/// How often what plays is looked at.
const POLL: Duration = Duration::from_millis(40);
/// The speaker is let go this long after the last sound.
const LINGER: Duration = Duration::from_secs(3);

/// Opens the speaker, or a test's.
pub(super) type OpenOutput = Arc<dyn Fn() -> Result<Box<dyn Output>, String> + Send + Sync>;

/// A voice and how it reads.
#[derive(Clone)]
pub(super) struct Reader {
    pub(super) speaker: Arc<dyn Speak>,
    pub(super) manner: Manner,
}

#[derive(Default)]
struct State {
    queue: VecDeque<(String, Reader)>,
    /// The piece being made, to stop it.
    making: Option<Cancel>,
    problem: Option<String>,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    output: Mutex<Option<Box<dyn Output>>>,
    wake: Condvar,
    open: OpenOutput,
}

pub(super) struct Mouth(Arc<Shared>);

impl Mouth {
    pub(super) fn new(open: OpenOutput) -> Result<Self, String> {
        let shared = Arc::new(Shared {
            state: Mutex::default(),
            output: Mutex::default(),
            wake: Condvar::new(),
            open,
        });
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("voice-reader".into())
            .spawn(move || worker.run())
            .map_err(|error| format!("Could not start reading aloud: {error}"))?;
        Ok(Self(shared))
    }

    pub(super) fn say(&self, pieces: Vec<String>, reader: &Reader) {
        if pieces.is_empty() {
            return;
        }
        let mut state = crate::lock(&self.0.state);
        let pieces = pieces.into_iter().map(|piece| (piece, reader.clone()));
        state.queue.extend(pieces);
        state.problem = None;
        drop(state);
        self.0.wake.notify_all();
    }

    /// Silence, now: nothing said before this is heard after it.
    pub(super) fn stop(&self) {
        self.0.stop();
    }

    /// Whether something is still to be heard.
    pub(super) fn speaking(&self) -> bool {
        let state = crate::lock(&self.0.state);
        !state.queue.is_empty() || state.making.is_some() || self.0.left() > 0.0
    }

    /// Whether all there is to read was made, and at most still plays.
    #[cfg(all(test, feature = "parakeet", feature = "tinyasr"))]
    pub(super) fn made(&self) -> bool {
        let state = crate::lock(&self.0.state);
        state.queue.is_empty() && state.making.is_none()
    }

    pub(super) fn level(&self) -> f32 {
        crate::lock(&self.0.output)
            .as_ref()
            .map_or(0.0, |output| output.level())
    }

    /// Why the last piece was not heard.
    pub(super) fn problem(&self) -> Option<String> {
        crate::lock(&self.0.state).problem.clone()
    }
}

impl Drop for Mouth {
    fn drop(&mut self) {
        crate::lock(&self.0.state).closed = true;
        self.0.stop();
    }
}

impl Shared {
    fn stop(&self) {
        let mut state = crate::lock(&self.state);
        state.queue.clear();
        if let Some(making) = state.making.take() {
            making.set();
        }
        // Under the state's lock, as samples are only added while the piece
        // they are of is the one being made.
        if let Some(output) = crate::lock(&self.output).as_mut() {
            output.clear();
        }
        drop(state);
        self.wake.notify_all();
    }

    fn left(&self) -> f32 {
        crate::lock(&self.output)
            .as_ref()
            .map_or(0.0, |output| output.left())
    }

    /// Lets go of a speaker that failed: what it had left will never play, so
    /// it would be waited for forever. What is still to be read opens another.
    fn drop_failed(&self, state: &mut State) {
        let mut output = crate::lock(&self.output);
        let Some((problem, left)) = output
            .as_ref()
            .and_then(|output| Some((output.problem()?, output.left())))
        else {
            return;
        };
        output.take();
        tracing::warn!(target: "moonframe::speech", "reading aloud: {problem}");
        if left > 0.0 && state.queue.is_empty() {
            state.problem = Some(problem);
        }
    }

    fn run(&self) {
        loop {
            let mut state = crate::lock(&self.state);
            let (text, reader, cancel) = loop {
                if state.closed {
                    drop(state);
                    crate::lock(&self.output).take();
                    return;
                }
                self.drop_failed(&mut state);
                let left = self.left();
                if left < AHEAD
                    && let Some((text, reader)) = state.queue.pop_front()
                {
                    let cancel = Cancel::default();
                    state.making = Some(cancel.clone());
                    break (text, reader, cancel);
                }
                let playing = left > 0.0;
                let open = crate::lock(&self.output).is_some();
                state = if playing || !state.queue.is_empty() {
                    self.wait(state, POLL)
                } else if open {
                    let state = self.wait(state, LINGER);
                    if state.queue.is_empty() && !state.closed {
                        crate::lock(&self.output).take();
                    }
                    state
                } else {
                    self.wake
                        .wait(state)
                        .unwrap_or_else(PoisonError::into_inner)
                };
            };
            drop(state);
            let result = self.make(&text, &reader, &cancel);
            let mut state = crate::lock(&self.state);
            if cancel.is_set() {
                continue;
            }
            state.making = None;
            if let Err(problem) = result {
                tracing::warn!(target: "moonframe::speech", "reading aloud: {problem}");
                state.problem = Some(problem);
                // The rest would fail the same way.
                state.queue.clear();
            }
        }
    }

    fn wait<'a>(
        &self,
        state: std::sync::MutexGuard<'a, State>,
        time: Duration,
    ) -> std::sync::MutexGuard<'a, State> {
        self.wake
            .wait_timeout(state, time)
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    fn make(&self, text: &str, reader: &Reader, cancel: &Cancel) -> Result<(), String> {
        // One that failed, as headphones were unplugged, is opened again.
        let usable = crate::lock(&self.output)
            .as_ref()
            .is_some_and(|output| output.problem().is_none());
        if !usable {
            let output = (self.open)()?;
            *crate::lock(&self.output) = Some(output);
        }
        // A rate error belongs to this piece, even if nothing reached the
        // speaker. Keep the first failure across the voice's callbacks.
        let mut playback = Ok(());
        let mut sink = |samples: &[f32], rate: u32| {
            let _state = crate::lock(&self.state);
            if playback.is_err() || cancel.is_set() {
                return;
            }
            if let Some(output) = crate::lock(&self.output).as_mut() {
                playback = output.push(samples, rate);
            }
        };
        let spoken = reader.speaker.say(text, &reader.manner, cancel, &mut sink);
        playback.and(spoken)
    }
}
