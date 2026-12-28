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
        let settled = Arc::new(AtomicBool::new(false));
        let pass = {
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
            state.asking.question = Some(Arc::clone(&settled));
            pass
        };
        let answer = (self.app.ask)(&settled);
        // Decided in Settings, or signed out, while the question was open.
        if settled.load(Ordering::SeqCst) {
            let state = self.lock();
            return if state.record.allowed {
                self.pass(&state)
            } else {
                Err(OFF.to_owned())
            };
        }
        self.lock().asking.question = None;
        if !answer? {
            let mut state = self.lock();
            let times = state.asking.refused.map_or(0, |(times, _)| times);
            state.asking.refused = Some((times + 1, Instant::now()));
            return Err(REFUSED.to_owned());
        }
        // The yes was for the mail of who was signed in then.
        if self.epoch() != pass.epoch {
            return Err(SIGNED_OUT.to_owned());
        }
        self.allow(true)?;
        Ok(pass)
    }

    fn pass(&self, state: &Inner) -> Result<Pass, String> {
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
        (state.record.allowed && self.epoch() == pass.epoch)
            .then_some(())
            .ok_or_else(|| OFF.to_owned())
    }

    /// What the user decides, or an agent gives up for them.
    pub fn allow(&self, allowed: bool) -> Result<(), String> {
        let done = self.change(|record| {
            record.allowed = allowed;
            record.off = !allowed;
        });
        self.lock().asking.reset();
        (self.app.withdraw)();
        (self.app.changed)();
        done
    }
}
