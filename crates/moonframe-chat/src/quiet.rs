//! Chats nobody sees, which a component starts to ask an agent something in
//! the background: `{ start = "<agent>", quiet = true, .. }`. Only the window
//! that started one hears its answer and ends it, so it goes with that window:
//! as it closes or, when the app quit first, as the next launch finds it.

use {
    crate::{Chats, State, lock, program::Process},
    moonframe_providers::{Handle, Origin},
    serde_json::{Value, json},
    std::sync::OnceLock,
};

/// The window a quiet chat goes with. Its number means something only in the
/// app that gave it, which a reload of the provider leaves running.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Tie {
    window: Origin,
    app: Option<Process>,
    /// The chat's program, from the moment it runs: the next launch ends it
    /// though it never listened, and no other that has its number since.
    pub(crate) program: Option<Process>,
}

/// This app, asked of the system once: it does not change.
fn this_app() -> Option<&'static Process> {
    static APP: OnceLock<Option<Process>> = OnceLock::new();
    APP.get_or_init(|| Process::of(std::process::id())).as_ref()
}

impl Tie {
    fn to(window: Origin) -> Self {
        Self {
            window,
            app: this_app().cloned(),
            program: None,
        }
    }

    /// What the `start` in `message`, sent from `window`, asks for.
    pub(crate) fn asked(message: &Value, window: Origin) -> Result<Option<Self>, String> {
        match message.get("quiet") {
            None | Some(Value::Null | Value::Bool(false)) => Ok(None),
            // What it left on another could not be ended by the next launch.
            Some(Value::Bool(true)) if message.get("host").is_some_and(Value::is_string) => {
                Err("a quiet chat runs on this computer".to_owned())
            },
            Some(Value::Bool(true)) => Ok(Some(Self::to(window))),
            Some(_) => Err("`quiet` is true or false".to_owned()),
        }
    }

    pub(crate) fn record(&self) -> Value {
        json!({
            "window": self.window.window(),
            "app": self.app.as_ref().map(Process::record),
            "program": self.program.as_ref().map(Process::record),
        })
    }

    /// The tie a chat was saved with; none for a chat that is not quiet.
    pub(crate) fn restore(saved: &Value) -> Option<Self> {
        saved.is_object().then(|| Self {
            window: saved["window"].as_u64().into(),
            app: Process::restore(&saved["app"]),
            program: Process::restore(&saved["program"]),
        })
    }

    /// Whether the app its window is in still runs.
    fn holds(&self) -> bool {
        let app = self.app.as_ref();
        app.is_some_and(|app| this_app() == Some(app) || app.runs())
    }
}

/// Whether nothing is left to end the chat of `record`, as it was saved.
pub(crate) fn is_left(record: &Value) -> bool {
    Tie::restore(&record["quiet"]).is_some_and(|tie| !tie.holds())
}

/// Ends the chats of `records`, which an app that quit left. It waits on their
/// programs, so with the state unlocked.
pub(crate) fn end_left(records: &[Value]) {
    let ties = records.iter().filter_map(|it| Tie::restore(&it["quiet"]));
    for program in ties.filter_map(|tie| tie.program) {
        program.end();
    }
}

/// Has the history forget the chats of `records` too.
pub(crate) fn forget_left(state: &mut State, records: &[Value]) {
    for id in records.iter().filter_map(|record| record["id"].as_str()) {
        state.history.forget(id, None);
    }
    state.unsaved |= !records.is_empty();
}

impl State {
    /// Whether the next launch may have to end the program of chat `id`, so
    /// which process that is has to be known.
    pub(crate) fn keeps_process(&self, id: &str) -> bool {
        self.is_warm(id) || self.chat(id).is_some_and(|chat| chat.quiet.is_some())
    }
}

impl Chats {
    /// `window` closed: ends the quiet chats it started.
    pub(crate) fn end_quiet(&mut self, host: &Handle, window: Origin) {
        let ids: Vec<String> = lock(&self.state)
            .chats
            .iter()
            .filter(|chat| {
                let tie = chat.quiet.as_ref();
                tie.is_some_and(|tie| tie.window == window && tie.app.as_ref() == this_app())
            })
            .map(|chat| chat.id.clone())
            .collect();
        for id in ids {
            self.end(host, &id, None);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests;
