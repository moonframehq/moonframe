//! The dispatch each of a provider's ordinary publications answers, carried
//! from its thread to the main thread's for the trace's arrows, which
//! [`crate::span!`]'s `flow_*` fields draw. Each `Event::Published` a
//! provider sends is noted here in the order sent, with its dispatch or
//! none, and the main thread takes one per event it routes, so a burst of
//! replies stays matched to its requests. Kept only while something records
//! spans, so without a trace it costs a callsite check.

use std::{
    collections::{BTreeMap, VecDeque},
    num::NonZeroU64,
    sync::{Mutex, PoisonError},
};

/// Notes kept per provider, beyond which the oldest go: events nobody
/// routes must not grow it forever.
const KEPT: usize = 1024;

static ANSWERED: Mutex<BTreeMap<String, VecDeque<Option<u64>>>> = Mutex::new(BTreeMap::new());

fn tracing() -> bool {
    tracing::enabled!(target: "moonframe::span", tracing::Level::TRACE)
}

/// Notes that `provider` is sending a publication, answering `dispatch` or
/// none: call once for each `Event::Published`, in the order sent.
pub fn answered(provider: &str, dispatch: Option<NonZeroU64>) {
    if !tracing() {
        return;
    }
    let mut answered = ANSWERED.lock().unwrap_or_else(PoisonError::into_inner);
    let queue = answered.entry(provider.to_owned()).or_default();
    if queue.len() == KEPT {
        queue.pop_front();
    }
    queue.push_back(dispatch.map(NonZeroU64::get));
}

/// The dispatch the next of `provider`'s publications answered, if any.
pub fn take(provider: &str) -> Option<u64> {
    if !tracing() {
        return None;
    }
    let mut answered = ANSWERED.lock().unwrap_or_else(PoisonError::into_inner);
    let queue = answered.get_mut(provider)?;
    let next = queue.pop_front().flatten();
    if queue.is_empty() {
        answered.remove(provider);
    }
    next
}

#[cfg(test)]
mod tests {
    use {
        super::*,
        tracing::{Event, Metadata, Subscriber, span},
    };

    /// Records nothing but enables every span, as the trace's layer does.
    struct Everything;

    impl Subscriber for Everything {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
            span::Id::from_u64(1)
        }

        fn record(&self, _: &span::Id, _: &span::Record<'_>) {}

        fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}

        fn event(&self, _: &Event<'_>) {}

        fn enter(&self, _: &span::Id) {}

        fn exit(&self, _: &span::Id) {}
    }

    #[test]
    fn a_burst_of_replies_stays_matched_to_its_requests() {
        tracing::subscriber::with_default(Everything, || {
            let (first, second) = (NonZeroU64::new(1), NonZeroU64::new(2));
            answered("burst", first);
            answered("burst", None);
            answered("burst", second);
            assert_eq!(take("burst"), Some(1));
            assert_eq!(take("burst"), None);
            assert_eq!(take("burst"), Some(2));
            assert_eq!(take("burst"), None);
        });
    }
}
