//! Host-side Tailor integration: non-blocking activity logging, idle miners,
//! consent-gated writer/proposer runs over `provider:acp`, and the trusted
//! `app:devtools` activity API.
//!
//! Main-thread discipline:
//! - Every interaction hook pushes onto [`ActivityLog`]'s bounded channel with
//!   non-blocking `try_send` (~200 ns, never waits on disk or locks).
//! - Idle mining uses a single debounced one-shot 60 s timer after user input,
//!   so an idle window runs zero timers and draws zero frames.
//! - All SQLite reads, mining passes, and memory file I/O run on GPUI's
//!   background executor, never on the UI thread.

// keep-sorted start
mod devtools;
mod persist;
mod prep;
mod replies;
mod tailor;
// keep-sorted end

pub(super) use tailor::TailorHub;
use {
    super::*,
    gpui_kit::base::input::InputEvent,
    moonframe_activity::{Event, Via, miners::SLOW_FRAME_MS, sanitize_name},
    std::time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Host-only `acp` sender ids matching `moonframe_acp::TAILOR_*`.
const TAILOR_WRITER: &str = "app:tailor:writer";
const TAILOR_SUGGESTER: &str = "app:tailor:suggester";
const TAILOR_PROPOSER: &str = "app:tailor:proposer";

/// Where an action came from.
struct Source {
    via: Via,
    /// The chord that brought it about, if one did.
    shortcut: Option<String>,
    /// The user clicked, or pressed Enter in a field.
    pressed: bool,
}

impl MoonframeApp {
    /// Dispatches `action` from `from` and records it in Tailor's local
    /// activity log with its input source (`via`), optional shortcut chord,
    /// and elapsed time when slow.
    pub(crate) fn dispatch_via(
        &mut self,
        from: &str,
        action: &Action,
        via: Via,
        shortcut: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = Source {
            via,
            shortcut,
            pressed: false,
        };
        self.dispatch_from(from, action, source, window, cx);
    }

    /// Dispatches what the user pressed: a click on a control. The rest, from
    /// a caret that moved to an agent using a view, is not a press.
    pub(crate) fn press(
        &mut self,
        from: &str,
        action: &Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = Source {
            via: Via::Click,
            shortcut: None,
            pressed: true,
        };
        self.dispatch_from(from, action, source, window, cx);
    }

    fn dispatch_from(
        &mut self,
        from: &str,
        action: &Action,
        source: Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Source {
            via,
            shortcut,
            pressed,
        } = source;
        let started = std::time::Instant::now();
        // A `ui.luau` component's controls only message it: the workspace
        // refuses the rest, and no window or page is the component's to drive.
        // Nor is one a mod someone sent may drive.
        if (moonframe_core::luau_mount::is_key(from) || moonframe_core::entries::is_received(from))
            && !matches!(action, Action::Send { .. })
        {
            return;
        }
        if let Action::Browser { to, id, command } = action {
            let owner = to.as_deref().unwrap_or(from);
            if let Some(url) = self.browsers.command(owner, id, *command)
                && moonframe_core::is_remote_url(&url)
            {
                cx.open_url(&url);
            }
            self.record_dispatch(from, action, via, shortcut, started.elapsed(), cx);
            return;
        }
        if let Action::Window(name) = action {
            let blocked_devtools = matches!(
                name.as_str(),
                moonframe_core::DEVTOOLS | moonframe_core::DEVTOOLS_ACTIVITY
            ) && from != moonframe_core::DEVTOOLS;
            if !from.starts_with(moonframe_core::DEMO) && !blocked_devtools {
                self.show_mod_window(name, None, None, None, cx);
                self.record_dispatch(from, action, via, shortcut, started.elapsed(), cx);
            }
            return;
        }
        let gesture = self.devtools_open()
            && from == moonframe_core::DEVTOOLS_ACTIVITY
            && matches!(via, Via::Click | Via::Key)
            && matches!(
                action,
                Action::Send { to, .. }
                    if to.is_none() || to.as_deref() == Some(moonframe_core::DEVTOOLS_ACTIVITY)
            );
        self.activity_user_gesture = gesture;
        let command = if pressed {
            self.workspace.dispatch_press(from, action)
        } else {
            self.workspace.dispatch(from, action)
        };
        if let Some(command) = command {
            self.run(from, command, window, cx);
        }
        self.flush(from, cx);
        self.activity_user_gesture = false;
        self.record_dispatch(from, action, via, shortcut, started.elapsed(), cx);
    }

    /// Dispatches a scrolled-viewport action (`Via::Scroll`).
    pub(crate) fn dispatch_scroll(
        &mut self,
        from: &str,
        action: &Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dispatch_via(from, action, Via::Scroll, None, window, cx);
    }

    /// Dispatches a text-field action (`Via::Type` for edits, `Via::Key` for submit/blur).
    /// Enter counts as a press.
    pub(crate) fn dispatch_input(
        &mut self,
        from: &str,
        action: &Action,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let via = if matches!(event, InputEvent::Change) {
            Via::Type
        } else {
            Via::Key
        };
        let source = Source {
            via,
            shortcut: None,
            pressed: matches!(event, InputEvent::PressEnter { .. }),
        };
        self.dispatch_from(from, action, source, window, cx);
    }

    /// Non-blocking hot-path hook for every dispatched control/key/menu/drag action.
    pub(crate) fn record_dispatch(
        &mut self,
        from: &str,
        action: &Action,
        via: Via,
        shortcut: Option<String>,
        elapsed: Duration,
        cx: &mut Context<Self>,
    ) {
        let Some(log) = &self.activity else {
            return;
        };
        if !log.is_recording() || from.starts_with(moonframe_core::DEMO) {
            return;
        }
        // Do not log interactions inside devtools itself (reduces noise).
        if matches!(
            from,
            moonframe_core::DEVTOOLS | moonframe_core::DEVTOOLS_ACTIVITY
        ) {
            return;
        }
        let mut event = match action {
            Action::Send { to, msg } => {
                // Only record `to` when it resolves to a real mounted slot;
                // otherwise fall back to `from` so an untrusted mod cannot
                // smuggle arbitrary text via a fake target like `"shell/" .. secret`.
                let resolved = to
                    .as_deref()
                    .and_then(|raw| self.workspace.recipient(from, raw));
                let target = match resolved.as_deref() {
                    Some(t) if self.workspace.slot(t).is_some() => t,
                    _ => from,
                };
                let (raw_module, raw_instance) = split_target(target);
                let module = sanitize_name(raw_module);
                let instance = raw_instance.map(|i| sanitize_name(&i));
                let is_palette = module.contains("palette")
                    || instance.as_deref().is_some_and(|i| i.contains("palette"));
                // Preserve `Via::Type` on palette fields so palette-miss miners
                // can pair typing with a subsequent dismiss/escape.
                let effective_via = if is_palette && via != Via::Type {
                    Via::Palette
                } else {
                    via
                };
                let mut ev = Event::from_message(log.app_name(), module, effective_via, msg);
                ev.instance = instance;
                ev
            },
            Action::Command(command) => {
                Event::new(log.app_name(), from, via, format!("command:{command:?}"))
            },
            Action::Browser { to, id, command } => {
                let owner = to
                    .as_deref()
                    .filter(|t| self.workspace.slot(t).is_some())
                    .unwrap_or(from);
                let (raw_module, _) = split_target(owner);
                let mut ev = Event::new(
                    log.app_name(),
                    raw_module,
                    via,
                    format!("browser:{command:?}"),
                );
                ev.instance = Some(sanitize_name(id));
                ev
            },
            Action::Window(name) => {
                let mut ev = Event::new(log.app_name(), from, Via::Window, "window:mod_open");
                if self.workspace.slot(name).is_some() {
                    ev.instance = Some(sanitize_name(name));
                }
                ev
            },
        };
        event.shortcut = shortcut;
        let ms = elapsed.as_secs_f32() * 1000.0;
        if ms >= SLOW_FRAME_MS {
            event.frame_ms = Some(ms);
        }
        log.record(event);
        self.hub.update(cx, |hub, cx| hub.note_activity(cx));
    }

    /// Logs a coalesced typing burst tick: ONLY the mod and field id, never text.
    pub(crate) fn record_typing(&mut self, owner: &str, field_id: &str, cx: &mut Context<Self>) {
        let Some(log) = &self.activity else {
            return;
        };
        if !log.is_recording()
            || matches!(
                owner,
                moonframe_core::DEVTOOLS | moonframe_core::DEVTOOLS_ACTIVITY
            )
        {
            return;
        }
        let (module, _) = split_target(owner);
        let mut ev = Event::new(log.app_name(), module, Via::Type, "type");
        ev.instance = Some(sanitize_name(field_id));
        log.record(ev);
        self.hub.update(cx, |hub, cx| hub.note_activity(cx));
    }

    /// Logs a window-level lifecycle event (focus, resize, theme, etc.).
    pub(crate) fn record_window(&self, name: &str) {
        let Some(log) = &self.activity else {
            return;
        };
        if !log.is_recording() {
            return;
        }
        log.record(Event::new(log.app_name(), "host", Via::Window, name));
    }

    #[cfg(all(test, unix, feature = "markdown"))]
    pub(crate) fn enable_test_activity(&mut self, cx: &mut Context<Self>) {
        let log = self.hub.update(cx, |hub, cx| {
            let tailor = TailorHub::open_in_memory(cx.background_executor().clone());
            let log = Arc::clone(&tailor.log);
            hub.tailor = Some(tailor);
            log
        });
        self.activity = Some(log);
    }

    /// Logs a `history` undo/redo step (section 1.2: undo of an agent's change).
    pub(super) fn record_history_step(&self, back: bool) {
        let Some(log) = &self.activity else {
            return;
        };
        if !log.is_recording() {
            return;
        }
        let name = if back {
            "history:undo"
        } else {
            "history:redo"
        };
        log.record(Event::new(log.app_name(), "history", Via::System, name));
    }
}

/// Formats a GPUI [`Keystroke`] as a short shortcut string (e.g. `"cmd-b"`),
/// returning `None` for plain unmodified typing characters so typed prose is
/// never captured in the shortcut column.
pub(crate) fn shortcut_chord(keystroke: &Keystroke) -> Option<String> {
    let m = keystroke.modifiers;
    let has_mod = m.platform || m.control || m.alt;
    if !has_mod && keystroke.key.chars().count() == 1 {
        return None;
    }
    let mut parts = Vec::with_capacity(5);
    if m.control {
        parts.push("ctrl");
    }
    if m.alt {
        parts.push("alt");
    }
    if m.shift {
        parts.push("shift");
    }
    if m.platform {
        parts.push("cmd");
    }
    parts.push(keystroke.key.as_str());
    Some(parts.join("-"))
}

fn split_target(target: &str) -> (&str, Option<String>) {
    if let Some((owner, rest)) = target.split_once('/') {
        (owner, Some(rest.to_owned()))
    } else if let Some((module, instance)) = target.split_once('#') {
        (module, Some(instance.to_owned()))
    } else {
        (target, None)
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}
