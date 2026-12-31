//! Chats nobody sees, which a component starts to ask an agent something in
//! the background: `{ start = "<agent>", quiet = true, .. }`. Only the window
//! that started one hears its answer and ends it, so it goes with that window:
//! as it closes or, when the app quit first, as the next launch finds it.

use {
    crate::{
        Chats, State, lock,
        program::{Process, end_program},
    },
    herdr_chat_protocol::EndpointId,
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
            "pid": self.app.as_ref().map(|app| app.pid),
            "born": self.app.as_ref().map(|app| &app.born),
        })
    }

    /// The tie a chat was saved with; none for a chat that is not quiet.
    pub(crate) fn restore(saved: &Value) -> Option<Self> {
        let saved = saved.as_object()?;
        let number = |key: &str| saved.get(key).and_then(Value::as_u64);
        let pid = number("pid").and_then(|pid| u32::try_from(pid).ok());
        let born = saved.get("born").and_then(Value::as_str);
        Some(Self {
            window: number("window").into(),
            app: pid.zip(born).map(|(pid, born)| Process {
                pid,
                born: born.to_owned(),
            }),
        })
    }

    /// Whether the app its window is in still runs.
    fn holds(&self) -> bool {
        self.app.as_ref().is_some_and(|app| {
            this_app() == Some(app) || Process::of(app.pid).as_ref() == Some(app)
        })
    }
}

/// Whether nothing is left to end the chat of `record`, as it was saved.
pub(crate) fn is_left(record: &Value) -> bool {
    Tie::restore(&record["quiet"]).is_some_and(|tie| !tie.holds())
}

/// Ends the chats of `records`, which an app that quit left. It waits on their
/// programs, so with the state unlocked.
pub(crate) fn end_left(records: &[Value]) {
    for record in records {
        let endpoint = record["endpoint"].as_str();
        let endpoint = endpoint.and_then(|endpoint| endpoint.parse::<EndpointId>().ok());
        let pid = record["pid"]
            .as_u64()
            .and_then(|pid| u32::try_from(pid).ok());
        end_program(endpoint.as_ref(), pid);
    }
}

/// Has the history forget the chats of `records` too.
pub(crate) fn forget_left(state: &mut State, records: &[Value]) {
    for id in records.iter().filter_map(|record| record["id"].as_str()) {
        state.history.forget(id, None);
    }
    state.unsaved |= !records.is_empty();
}

impl Chats {
    /// `window` closed: ends the quiet chats it started.
    pub(crate) fn end_quiet(&mut self, host: &Handle, window: Origin) {
        let tie = Tie::to(window);
        let ids: Vec<String> = lock(&self.state)
            .chats
            .iter()
            .filter(|chat| chat.quiet.as_ref() == Some(&tie))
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
