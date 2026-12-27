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

/// End of the main element build. A benchmark can additionally require a
/// named, enabled local button in the shell. Never log its name, dispatch
/// input, borrow a live workspace in normal operation or schedule a frame.
#[inline]
pub fn first_view<W: std::ops::Deref<Target = crate::Workspace>>(
    stage: &'static str,
    workspace: impl FnOnce() -> W,
) {
    static DONE: AtomicBool = AtomicBool::new(false);
    if !enabled() || DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    record(stage);
    if let Ok(label) = std::env::var("MOONFRAME_STARTUP_BUTTON")
        && has_button(&workspace(), &label)
    {
        record("startup_button_ready");
    }
}

/// The first frame whose shell shows the text `MOONFRAME_STARTUP_TEXT` names,
/// such as a word of the conversation the app opens on: what someone waits
/// for, which may come frames after the first. Costs nothing unless asked
/// for, and nothing more once found.
#[inline]
pub fn showing<W: std::ops::Deref<Target = crate::Workspace>>(workspace: impl FnOnce() -> W) {
    static DONE: AtomicBool = AtomicBool::new(false);
    static TEXT: OnceLock<Option<String>> = OnceLock::new();
    if !enabled() || DONE.load(Ordering::Relaxed) {
        return;
    }
    let text = TEXT.get_or_init(|| std::env::var("MOONFRAME_STARTUP_TEXT").ok());
    let Some(text) = text.as_deref().filter(|text| !text.is_empty()) else {
        return;
    };
    if has_text(&workspace(), text) {
        mark_once(&DONE, "startup_text_shown");
    }
}

fn has_text(workspace: &crate::Workspace, text: &str) -> bool {
    workspace
        .view_tree(crate::SHELL, &|_| true, &|_, _| None)
        .is_ok_and(|tree| tree.nodes.iter().any(|node| node.name.contains(text)))
}

fn has_button(workspace: &crate::Workspace, label: &str) -> bool {
    workspace.problems().is_empty()
        && workspace
            .view_tree(crate::SHELL, &|_| true, &|_, _| None)
            .is_ok_and(|tree| {
                !tree.truncated
                    && tree.nodes.iter().any(|node| {
                        node.role == "button"
                            && node.name == label
                            && node.local_message
                            && !node.disabled
                    })
            })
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
    fn readiness_requires_an_enabled_local_button() -> Result<(), Box<dyn std::error::Error>> {
        use crate::{Acting, SHELL, ViewAct, Workspace};

        let dir = tempfile::tempdir()?;
        std::fs::write(
            dir.path().join("main.luau"),
            r#"return mod {
                init = function() return { count = 0 } end,
                update = function(state, msg)
                    if msg == "inc" then state.count += 1 end
                end,
                view = function(state) return ui.column {
                    ui.text "Label",
                    ui.button { "Tick " .. state.count, msg = "inc" },
                    ui.button { "Wait", msg = "inc", disabled = true },
                    ui.button { "Remote", msg = "inc", to = "other" },
                } end,
            }"#,
        )?;
        let mut ws = Workspace::open_for_window(dir.path(), true, None, Default::default());
        assert!(has_button(&ws, "Tick 0"), "{:?}", ws.problems());
        for name in ["Label", "Wait", "Remote", "Missing"] {
            assert!(!has_button(&ws, name));
        }
        let tree = ws.view_tree(SHELL, &|_| true, &|_, _| None)?;
        let tick = tree
            .nodes
            .iter()
            .find(|n| n.name == "Tick 0")
            .ok_or("no tick")?;
        let Acting::Send { owner, action } =
            ws.view_act(SHELL, &|_| true, &tick.reference, &ViewAct::Click)?
        else {
            return Err("button lost its click".into());
        };
        ws.dispatch(&owner, &action);
        assert!(has_button(&ws, "Tick 1"));
        Ok(())
    }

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
