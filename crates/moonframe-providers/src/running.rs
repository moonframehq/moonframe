//! A worker's message route, cancellation, and staged predecessor.

use {
    crate::{Message, fingerprint::Fingerprint},
    moonframe_core::entries::Entry,
    std::{
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        time::Duration,
    },
};

pub(super) struct Running {
    pub(super) proof: Option<Arc<crate::correlation::Proof>>,
    pub(super) fallback: Arc<Mutex<Option<Box<Running>>>>,
    pub(super) entry: Option<Entry>,
    pub(super) messages: mpsc::Sender<Message>,
    pub(super) wake_native: bool,
    pub(super) stop: Arc<AtomicBool>,
    pub(super) ready: Arc<AtomicBool>,
    /// None once explicitly asked to restart, whatever the folder holds.
    pub(super) fingerprint: Option<Fingerprint>,
    pub(super) follows_project: bool,
    /// How long shutdown allows it, and whether its worker has left.
    pub(super) leaving: Option<(Duration, Arc<AtomicBool>)>,
}

impl Running {
    pub(super) fn collect_leaving(&self, leaving: &mut Vec<(Duration, Arc<AtomicBool>)>) {
        if let Some(wait) = &self.leaving {
            leaving.push(wait.clone());
        }
        if let Some(old) = self
            .fallback
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
        {
            old.collect_leaving(leaving);
        }
    }

    pub(super) fn healthy(&self) -> bool {
        self.ready.load(Ordering::Acquire)
            || self
                .fallback
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
                .is_some_and(|old| old.healthy())
    }

    pub(super) fn send(
        &mut self,
        mut message: Message,
        cause: Option<moonframe_core::causal::RequestCause>,
    ) -> Result<(), mpsc::SendError<Message>> {
        let mut fallback = self.fallback.lock().unwrap_or_else(PoisonError::into_inner);
        match fallback.as_mut() {
            Some(old) => old.send(message, cause),
            None => {
                // A worker may hold a transient strong reference during claim.
                if let Some(old) = self.proof.take() {
                    old.retire();
                }
                if self.wake_native {
                    self.proof =
                        cause.map(|token| crate::correlation::Proof::new(token, &self.stop));
                }
                if let Some(dispatch) = &mut message.origin {
                    dispatch.ticket = self.proof.as_ref().map(Arc::downgrade);
                }
                self.messages.send(message)
            },
        }
    }

    /// Remove finished or superseded unready candidates from the chain when
    /// retrying, cancelling any unready build so it cannot race or activate
    /// over a newer reload while preserving the healthy fallback underneath.
    pub(super) fn live(mut previous: Option<Self>) -> Option<Self> {
        while previous.as_ref().is_some_and(|old| {
            let left = old
                .leaving
                .as_ref()
                .is_some_and(|(_, left)| left.load(Ordering::Acquire));
            let superseded_unready = !old.ready.load(Ordering::Acquire)
                && old
                    .fallback
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .is_some();
            left || superseded_unready
        }) {
            let Some(old) = previous.take() else {
                break;
            };
            // Take fallback before dropping `old` so `old.drop()` signals
            // `old.stop = true` without stopping the healthy fallback underneath.
            let next = old
                .fallback
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .take()
                .map(|inner| *inner);
            drop(old);
            previous = next;
        }
        previous
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Desktop callbacks can retain senders. Wake a parked native worker
        // explicitly rather than relying on channel disconnection.
        if self.wake_native {
            let _ = self.messages.send(Message {
                from: String::new(),
                data: moonframe_core::Data::Nil,
                origin: None,
                desktop_event: None,
            });
        }
        self.fallback
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
    }
}
