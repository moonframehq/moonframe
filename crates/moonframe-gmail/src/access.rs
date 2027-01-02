//! Whether the app's agents may read the mail: the user is asked once, and
//! can change it in Settings.

use {
    crate::gmail::{Gmail, Inner},
    std::{
        sync::{
            Arc, PoisonError,
            atomic::{AtomicBool, Ordering},
        },
        time::{Duration, Instant},
    },
};

/// How long after a no the user is left alone, and how many they may say
/// before the next launch.
const AGAIN: Duration = Duration::from_secs(10);
const REFUSALS: u32 = 3;
const OFF: &str = "the user turned this off; they can turn it on in Settings, Connections";
const REFUSED: &str = "the user said no: talk with them first";
pub(crate) const SIGNED_OUT: &str =
    "Gmail is not connected: they can sign in under Settings, Gmail";

/// A question the user has not answered, and the noes they gave.
#[derive(Default)]
pub(crate) struct Asking {
    question: Option<Arc<AtomicBool>>,
    refused: Option<(u32, Instant)>,
}

impl Asking {
    /// Notes a question to the user: true once it is taken back.
    pub fn open(&mut self) -> Arc<AtomicBool> {
        Arc::clone(self.question.insert(Arc::default()))
    }

    /// Takes the question back, if there is one.
    pub fn settle(&mut self) {
        if let Some(question) = self.question.take() {
            question.store(true, Ordering::SeqCst);
        }
    }

    /// The user decided anew.
    pub fn reset(&mut self) {
        self.settle();
        self.refused = None;
    }
}

/// Which mail a request may read, for as long as [`Gmail::still`] says so.
pub(crate) struct Pass {
    pub email: String,
    epoch: u64,
}

impl Gmail {
    /// Waits for the user's yes, if they did not give it before.
    pub fn allowed(&self) -> Result<Pass, String> {
        let _one = self.asks.lock().unwrap_or_else(PoisonError::into_inner);
        let (pass, question) = {
            let mut state = self.lock();
            let pass = self.pass(&state)?;
            if state.record.allowed {
                return Ok(pass);
            }
            if state.record.off {
                return Err(OFF.to_owned());
            }
            if (state.asking.refused)
                .is_some_and(|(times, last)| times >= REFUSALS || last.elapsed() < AGAIN)
            {
                return Err(REFUSED.to_owned());
            }
            (pass, state.asking.open())
        };
        let answer = (self.app.ask)(&question);
        let agreed = self.answered(&question, answer);
        let mut state = self.lock();
        state.asking.question = None;
        if agreed? {
            // The user may have signed out since: `still` is asked as well.
            return Ok(pass);
        }
        // Decided in Settings, or signed out, while the question was open.
        let now = self.pass(&state)?;
        if state.record.allowed {
            return Ok(now);
        }
        Err(if state.record.off {
            OFF
        } else {
            REFUSED
        }
        .to_owned())
    }

    /// Keeps the answer to `question`, unless the user decided otherwise
    /// since it was asked, which takes the question back. Whether it was a
    /// yes that is kept.
    pub(crate) fn answered(
        &self,
        question: &AtomicBool,
        answer: Result<bool, String>,
    ) -> Result<bool, String> {
        if question.load(Ordering::SeqCst) {
            return Ok(false);
        }
        if !answer? {
            let mut state = self.lock();
            let times = state.asking.refused.map_or(0, |(times, _)| times);
            state.asking.refused = Some((times + 1, Instant::now()));
            return Ok(false);
        }
        let mut kept = false;
        self.change(
            |_, record| {
                // Every decision settles the question in a change of its
                // own, and those come one after the other.
                kept = !question.load(Ordering::SeqCst);
                record.allowed |= kept;
                Ok(())
            },
            |_| {},
        )?;
        if kept {
            (self.app.changed)();
        }
        Ok(kept)
    }

    fn pass(&self, state: &Inner) -> Result<Pass, String> {
        state.readable()?;
        let sign_in = state.record.sign_in.as_ref().ok_or(SIGNED_OUT)?;
        Ok(Pass {
            email: sign_in.email.clone(),
            epoch: self.epoch(),
        })
    }

    /// Whether what was read with `pass` may be told: the user may have
    /// taken it back, or signed out, meanwhile.
    pub fn still(&self, pass: &Pass) -> Result<(), String> {
        let state = self.lock();
        (state.record.allowed && self.epoch() == pass.epoch && !self.is_over())
            .then_some(())
            .ok_or_else(|| OFF.to_owned())
    }

    /// What the user decides, or an agent gives up for them.
    pub fn allow(&self, allowed: bool) -> Result<(), String> {
        let done = self.change(
            |state, record| {
                state.asking.reset();
                state.readable()?;
                record.allowed = allowed;
                record.off = !allowed;
                Ok(())
            },
            |_| {},
        );
        (self.app.withdraw)();
        (self.app.changed)();
        done
    }
}
