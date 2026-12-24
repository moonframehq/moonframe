//! The dispatch a provider's ordinary publication answers, carried from its
//! thread to the main thread's for the trace's arrows, which
//! [`crate::span!`]'s `flow_*` fields draw. A publication with a revision
//! carries its dispatch itself; one without has only this. Kept only while
//! something records spans, so without a trace it costs a callsite check.

use std::{collections::BTreeMap, num::NonZeroU64, sync::Mutex};

static ANSWERED: Mutex<BTreeMap<String, u64>> = Mutex::new(BTreeMap::new());

fn tracing() -> bool {
    tracing::enabled!(target: "moonframe::span", tracing::Level::TRACE)
}

/// Notes that `provider` published while answering `dispatch`. A later
/// answer before the main thread takes it replaces it.
pub fn answered(provider: &str, dispatch: Option<NonZeroU64>) {
    if let Some(dispatch) = dispatch
        && tracing()
    {
        ANSWERED
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(provider.to_owned(), dispatch.get());
    }
}

/// The dispatch `provider`'s publication answered, once.
pub fn take(provider: &str) -> Option<u64> {
    if !tracing() {
        return None;
    }
    ANSWERED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(provider)
}
