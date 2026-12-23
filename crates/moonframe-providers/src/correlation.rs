//! Single-use evidence for native Latest only. One strong owner per live
//! Running. A later send (even untraced), replacement or shutdown retires
//! it without searching by provider, sequence, thread or arrival time.
use {
    moonframe_core::causal::RequestCause,
    std::sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests;

const SENT: u8 = 0;
const CLAIMED: u8 = 1;
const COMPLETE: u8 = 2;
const CLOSED: u8 = 3;

pub(crate) struct Proof {
    run: Weak<AtomicBool>,
    token: RequestCause,
    state: AtomicU8,
}

pub(crate) type Ticket = Option<Weak<Proof>>;

impl Proof {
    pub(crate) fn new(token: RequestCause, stop: &Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            run: Arc::downgrade(stop),
            token,
            state: AtomicU8::new(SENT),
        })
    }

    // A receive that schedules several jobs cannot prove a unique answer.
    pub(crate) fn claim(ticket: &Ticket) -> Ticket {
        let proof = ticket.as_ref()?.upgrade()?;
        if proof
            .state
            .compare_exchange(SENT, CLAIMED, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            proof.state.store(CLOSED, Ordering::Release);
            return None;
        }
        ticket.clone()
    }

    pub(crate) fn finish(ticket: &Ticket) {
        if let Some(proof) = ticket.as_ref().and_then(Weak::upgrade) {
            let _ = proof.state.compare_exchange(
                CLAIMED,
                COMPLETE,
                Ordering::Release,
                Ordering::Relaxed,
            );
        }
    }

    pub(crate) fn retire(&self) {
        self.state.store(CLOSED, Ordering::Release);
    }

    pub(crate) fn take(ticket: &Ticket, run: Option<&Arc<AtomicBool>>) -> Option<RequestCause> {
        let proof = ticket.as_ref()?.upgrade()?;
        let run = run?;
        if !Weak::ptr_eq(&proof.run, &Arc::downgrade(run)) || run.load(Ordering::Acquire) {
            return None;
        }
        // A mailbox drained before receive returned could still be one of many.
        (proof.state.swap(CLOSED, Ordering::AcqRel) == COMPLETE).then_some(proof.token)
    }
}
