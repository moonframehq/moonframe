//! The perf log (`moonframe::perf`): timings worth seeing only when slow.

pub mod answers;
pub mod startup;

use std::time::Duration;

/// Work that took this long is logged at `info`; anything quicker only at
/// `debug`, so a fast app keeps a quiet log.
pub const SLOW: Duration = Duration::from_millis(8);

/// Work that took this long is logged at `warn`: a whole frame at 60 Hz.
pub const VERY_SLOW: Duration = Duration::from_millis(16);

/// Logs to `moonframe::perf` at a level chosen by how long `$elapsed` took:
/// `debug` under [`SLOW`], `info` from it, `warn` from [`VERY_SLOW`].
#[macro_export]
macro_rules! perf {
    ($elapsed:expr, $($arg:tt)+) => {{
        let elapsed: ::std::time::Duration = $elapsed;
        if elapsed >= $crate::perf::VERY_SLOW {
            ::tracing::warn!(target: "moonframe::perf", $($arg)+);
        } else if elapsed >= $crate::perf::SLOW {
            ::tracing::info!(target: "moonframe::perf", $($arg)+);
        } else {
            ::tracing::debug!(target: "moonframe::perf", $($arg)+);
        }
    }};
}

/// Opens a span for the trace (`MOONFRAME_TRACE`), at `trace` level under
/// the target `moonframe::span`, so it costs a disabled callsite check unless
/// something records it. Enter it with `let _span = span!(..).entered();`.
///
/// A span can link work across threads with a flow: give the span that
/// starts it `flow_start = id`, a span on another thread that carries it on
/// `flow_step = id`, and the span where it ends `flow_end = id`, the same
/// `u64` (such as a provider dispatch's sequence). Perfetto draws an arrow
/// between them.
#[macro_export]
macro_rules! span {
    ($name:literal $(, $($field:tt)*)?) => {
        ::tracing::trace_span!(target: "moonframe::span", $name $(, $($field)*)?)
    };
}

/// Wall-clock anchor for joining interaction traces to a same-machine probe.
/// Read only inside enabled trace events. Use Instant for elapsed work.
pub fn unix_micros() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_micros()
}

/// Opt-in timestamps for matching isolated interactions to an external
/// presentation probe. Logs scope names, never message or state payloads.
/// Wall time is for joining processes only. Use Instant for elapsed time
/// in the app.
#[inline]
pub fn mark(stage: &'static str, scope: &str) {
    tracing::trace!(
        target: "moonframe::interaction",
        "interaction {} {} {}",
        unix_micros(),
        stage,
        scope.escape_debug()
    );
}

/// Both numbers are local to a single worker lifetime. A user request
/// advances both. A watcher refresh only advances the generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderRevision {
    pub request: u64,
    pub generation: u64,
}

/// A live latest-only worker has a dedicated thread for its whole lifetime.
/// Its opaque identity distinguishes restarts within this process. An offline
/// recording carries only the reproducible counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderInput {
    pub worker: Option<std::thread::ThreadId>,
    /// Local to the provider manager. Absent for startup and direct updates.
    pub dispatch: Option<std::num::NonZeroU64>,
    pub revision: ProviderRevision,
}

impl From<ProviderRevision> for ProviderInput {
    fn from(revision: ProviderRevision) -> Self {
        Self {
            worker: None,
            dispatch: None,
            revision,
        }
    }
}

/// A job-local input revision, independent of the workspace cache stamp.
/// Kept separate from the original click probe's stage records.
#[inline]
pub fn revision(stage: &'static str, scope: &str, input: impl Into<ProviderInput>) {
    let input = input.into();
    tracing::trace!(
        target: "moonframe::interaction",
        at_us=%unix_micros(), worker=?input.worker, dispatch=?input.dispatch,
        request=input.revision.request, generation=input.revision.generation,
        stage, scope = %scope.escape_debug(), "provider revision"
    );
}

/// Inspect an existing list layout without walking rows, waking a window
/// or logging row contents. Ranges are zero-based and end-exclusive.
#[inline]
pub fn list(
    renderer: &'static str,
    owner: &str,
    id: &str,
    count: usize,
    height: f32,
    shown: &std::ops::Range<usize>,
    built: &std::ops::Range<usize>,
) {
    tracing::trace!(
        target: "moonframe::lists",
        renderer, owner = %owner.escape_debug(), list = %id.escape_debug(),
        count, height, ?shown, ?built,
        covered = (built.start <= shown.start && built.end >= shown.end),
        "list viewport"
    );
}
