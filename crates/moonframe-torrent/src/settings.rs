//! The settings window: the engine's settings read from `app/preferences`
//! while the window is open, each change sent at once through
//! `app/setPreferences` (both engines answer them), with undo for the last.
//!
//! Messages, from a writer: `settings = "read"` (the window opened) or
//! `"close"`; `settings = { set = { key = value } }` in shown units (KiB/s
//! for rates, lists for line lists); from a text field, with its `value`
//! beside: `settings = { field = key }` (the value), `settings = { append
//! = key }` (a line added to a list), `settings = { category = name }` (its
//! folder); `settings = "undo"`. A value equal to the one shown is not sent.
//!
//! Publishes `settings` while the window is open, else nil: `{ values,
//! defaults, locks = { key = why }, categories = { { name, path } }, undo
//! = { keys }?, saved = { keys }, error? }`. `values` holds only what the
//! engine reports, so a setting the engine lacks is not shown. Settings the
//! VPN guard holds are locked and refused: the window never loosens it.

mod fields;
#[cfg(test)]
mod tests;

use {
    crate::{Provider, qbit::Failure, storage::invalid},
    serde_json::{Map, Value, json},
    std::time::{Duration, Instant},
};

/// How often an open window reads the engine's settings again, for what
/// the guard or another client changed.
const REREAD: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct Window {
    open: bool,
    /// The engine read, and when.
    url: String,
    read_at: Option<Instant>,
    values: Value,
    categories: Value,
    /// The last change: the engine's values before it.
    undo: Option<Map<String, Value>>,
    saved: Vec<String>,
    error: Option<String>,
    /// The engine's "Add torrents stopped", read once per server, for the
    /// Add dialog's default; and when a read last failed, to try again.
    add_stopped: Option<(String, bool)>,
    add_stopped_failed: Option<Instant>,
}

impl Window {
    /// The window after a server switch: open as it was, nothing of the
    /// last server's values or undo.
    pub(crate) fn follow(self) -> Self {
        Self {
            open: self.open,
            ..Self::default()
        }
    }
}

/// The engine's "Add torrents stopped" in `preferences` (qBittorrent 5 and
/// the built-in engine, or 4's name).
fn add_stopped(preferences: &Value) -> bool {
    ["add_stopped_enabled", "start_paused_enabled"]
        .iter()
        .any(|key| preferences[*key] == true)
}

impl Provider {
    pub(crate) fn settings_message(&mut self, message: &Value) {
        let request = &message["settings"];
        let text = &message["value"];
        let result = match request {
            Value::String(word) if word == "read" => {
                self.window.open = true;
                self.window.saved.clear();
                self.read_settings()
            },
            Value::String(word) if word == "close" => {
                self.window = Window::default();
                Ok(())
            },
            Value::String(word) if word == "undo" => self.undo_settings(),
            _ => {
                if let Some(set) = request.get("set").and_then(Value::as_object) {
                    self.set_settings(set)
                } else if let Some(key) = request["field"].as_str() {
                    self.set_settings(&Map::from_iter([(key.to_owned(), text.clone())]))
                } else if let Some(key) = request["append"].as_str() {
                    let mut list = self.window.values[key]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                    list.push(json!(text.as_str().unwrap_or("").trim()));
                    self.set_settings(&Map::from_iter([(key.to_owned(), Value::Array(list))]))
                } else if let Some(name) = request["category"].as_str() {
                    self.category_folder(name, text.as_str().unwrap_or(""))
                } else {
                    Err(invalid("Unknown settings request"))
                }
            },
        };
        self.window.error = result.err().map(|e| e.to_string());
    }

    /// Read again when the engine changed or a while has passed.
    pub(crate) fn settings_step(&mut self) {
        let Some(client) = self.client.as_mut().filter(|_| self.connected) else {
            return;
        };
        let url = client.url().to_owned();
        if self
            .window
            .add_stopped
            .as_ref()
            .is_none_or(|(read, _)| *read != url)
        {
            // Once per server; a failed read is tried again a while later,
            // and until then the Add dialog keeps its own default.
            if self
                .window
                .add_stopped_failed
                .is_none_or(|at| at.elapsed() >= REREAD)
            {
                match client.get_json("app/preferences") {
                    Ok(preferences) => {
                        self.window.add_stopped = Some((url.clone(), add_stopped(&preferences)));
                        self.window.add_stopped_failed = None;
                    },
                    Err(_) => self.window.add_stopped_failed = Some(Instant::now()),
                }
            }
        }
        if !self.window.open {
            return;
        }
        if url != self.window.url {
            // Another server: its values, never the last one's undo.
            self.window.undo = None;
            self.window.saved.clear();
        }
        let due = self.window.read_at.is_none_or(|at| at.elapsed() >= REREAD);
        if (url != self.window.url || due)
            && let Err(e) = self.read_settings()
        {
            self.window.error = Some(e.to_string());
        }
    }

    /// Whether the Add dialog starts torrents stopped by default.
    pub(crate) fn adds_stopped(&self) -> bool {
        self.window.add_stopped.as_ref().is_some_and(|(_, on)| *on)
    }

    fn read_settings(&mut self) -> Result<(), Failure> {
        let client = self
            .client
            .as_mut()
            .filter(|_| self.connected)
            .ok_or_else(|| invalid("Connect first"))?;
        let current = client.get_json("app/preferences")?;
        let categories = client.get_json("torrents/categories")?;
        self.window.url = client.url().to_owned();
        self.window.read_at = Some(Instant::now());
        self.window.add_stopped = Some((self.window.url.clone(), add_stopped(&current)));
        let mut values = json!({});
        for (key, kind, _) in fields::FIELDS {
            if let Some(value) = current.get(*key) {
                values[*key] = fields::shown(*kind, value);
            }
        }
        self.window.values = values;
        self.window.categories = categories
            .as_object()
            .into_iter()
            .flatten()
            .map(|(name, entry)| json!({ "name": name, "path": entry["savePath"] }))
            .collect();
        Ok(())
    }

    fn locked(&self, key: &str) -> Result<(), Failure> {
        match self
            .guard
            .as_ref()
            .and_then(|guard| guard.locks().into_iter().find(|(locked, _)| *locked == key))
        {
            Some((_, why)) => Err(invalid(&why)),
            None => Ok(()),
        }
    }

    /// Send `changes` (engine values), keeping what they replace for undo.
    fn send_settings(&mut self, changes: Map<String, Value>) -> Result<(), Failure> {
        for key in changes.keys() {
            self.locked(key)?;
        }
        let client = self
            .client
            .as_mut()
            .filter(|_| self.connected)
            .ok_or_else(|| invalid("Connect first"))?;
        let before = client.get_json("app/preferences")?;
        let undo = changes
            .keys()
            .filter_map(|key| before.get(key).map(|value| (key.clone(), value.clone())))
            .collect();
        client.post_form("app/setPreferences", &[(
            "json",
            &Value::Object(changes.clone()).to_string(),
        )])?;
        self.window.undo = Some(undo);
        self.window.saved = changes.keys().cloned().collect();
        self.read_settings()
    }

    fn set_settings(&mut self, set: &Map<String, Value>) -> Result<(), Failure> {
        let client = self
            .client
            .as_ref()
            .filter(|_| self.connected)
            .ok_or_else(|| invalid("Connect first"))?;
        let mut changes = Map::new();
        for (key, value) in set {
            let kind =
                fields::find(key).ok_or_else(|| invalid("Riptide does not change that setting"))?;
            let engine = fields::engine_value(client, key, kind, value)?;
            // A field left without a change sends nothing.
            if fields::shown(kind, &engine) != self.window.values[key.as_str()] {
                changes.insert(key.clone(), engine);
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        self.send_settings(changes)
    }

    fn undo_settings(&mut self) -> Result<(), Failure> {
        let undo = self
            .window
            .undo
            .take()
            .ok_or_else(|| invalid("Nothing to undo"))?;
        let client = self
            .client
            .as_ref()
            .filter(|c| self.connected && c.url() == self.window.url)
            .ok_or_else(|| invalid("Nothing to undo on this server"))?;
        // What the engine had is checked as if typed (bounds, folders,
        // addresses), then sent exactly as it was: a rate of 512 B/s shows
        // as 0 KiB/s but goes back as 512.
        for (key, value) in &undo {
            let kind =
                fields::find(key).ok_or_else(|| invalid("Riptide does not change that setting"))?;
            fields::engine_value(client, key, kind, &fields::shown(kind, value))?;
        }
        self.send_settings(undo)?;
        // Undo once: what it replaced is not kept for another.
        self.window.undo = None;
        Ok(())
    }

    fn category_folder(&mut self, name: &str, path: &str) -> Result<(), Failure> {
        let path = path.trim();
        let Some(entry) = self
            .window
            .categories
            .as_array()
            .and_then(|list| list.iter().find(|c| c["name"] == name))
        else {
            return Err(invalid("No such category"));
        };
        if entry["path"] == path {
            return Ok(());
        }
        let client = self
            .client
            .as_mut()
            .filter(|_| self.connected)
            .ok_or_else(|| invalid("Connect first"))?;
        if !path.is_empty() {
            crate::storage::destination(client, path)?;
        }
        client.post_form("torrents/editCategory", &[
            ("category", name),
            ("savePath", path),
        ])?;
        self.window.saved = vec![format!("category:{name}")];
        // Undo is for settings: it must not reverse an earlier one now.
        self.window.undo = None;
        self.read_settings()
    }

    /// What `settings` publishes: nil while the window is closed.
    pub(crate) fn settings_json(&self) -> Value {
        if !self.window.open {
            return Value::Null;
        }
        let native = self.client.as_ref().is_some_and(|c| c.url() == "native");
        let locks: Map<String, Value> = self
            .guard
            .iter()
            .flat_map(crate::vpn::Guard::locks)
            .map(|(key, why)| (key.to_owned(), json!(why)))
            .collect();
        json!({
            "values": self.window.values,
            "defaults": fields::defaults(native),
            "locks": locks,
            "categories": self.window.categories,
            "undo": self.window.undo.as_ref().map(|undo| undo.keys().collect::<Vec<_>>()),
            "saved": self.window.saved,
            "error": self.window.error,
        })
    }
}
