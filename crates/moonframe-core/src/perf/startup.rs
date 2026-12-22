//! Lightweight opt-in startup stage logger (`MOONFRAME_STARTUP_LOG=1`).
//!
//! Disabled by default; checking [`enabled`] is a single `OnceLock<bool>` read
//! so production launches with the env var unset pay zero formatting or I/O.

use std::{
    io::{self, Write as _},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

struct Origin {
    start: Instant,
    wall_us: u128,
}

static ENABLED: OnceLock<bool> = OnceLock::new();
static ORIGIN: OnceLock<Origin> = OnceLock::new();

/// Whether `MOONFRAME_STARTUP_LOG` is active in this process.
#[inline]
pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        std::env::var_os("MOONFRAME_STARTUP_LOG")
            .is_some_and(|value| !value.is_empty() && value != "0")
    })
}

fn origin() -> &'static Origin {
    ORIGIN.get_or_init(|| Origin {
        start: Instant::now(),
        wall_us: super::unix_micros(),
    })
}

/// Records `stage` with monotonic milliseconds since the first startup mark
/// and a wall-clock microsecond timestamp anchored to that monotonic origin.
#[inline]
pub fn mark(stage: &'static str) {
    if !enabled() {
        return;
    }
    record(stage);
}

/// Records `stage` at most once per process, using the caller's `guard`.
#[inline]
pub fn mark_once(guard: &AtomicBool, stage: &'static str) {
    if !enabled() {
        return;
    }
    if !guard.swap(true, Ordering::Relaxed) {
        record(stage);
    }
}

#[cold]
#[inline(never)]
fn record(stage: &'static str) {
    let base = origin();
    let elapsed = base.start.elapsed();
    let wall_us = base.wall_us.saturating_add(elapsed.as_micros());
    let ms = elapsed.as_secs_f64() * 1_000.0;
    let mut stderr = io::stderr().lock();
    let _ = writeln!(
        stderr,
        "moonframe_startup stage={stage} ms={ms:.3} wall_us={wall_us}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disabled_when_env_unset_and_mark_is_noop() {
        if std::env::var_os("MOONFRAME_STARTUP_LOG").is_none() {
            assert!(!enabled());
            let guard = AtomicBool::new(false);
            mark("test_stage");
            mark_once(&guard, "test_stage_once");
            assert!(!guard.load(Ordering::Relaxed));
        }
    }
}
