//! Automation and the desktop: the alternative speed schedule and the
//! program run on a torrent (the engine's preferences), Quiet mode, watch
//! folders, notifications, the Dock's progress and keeping the computer
//! awake.
//!
//! What the system shows goes through the `desktop` mod: the provider sends
//! it `{ notify = { title, body, id } }`, `{ dock = { progress, badge } }`
//! and `{ awake = bool }`, each only when it changes, and the mod passes
//! them to `app:notify`, `app:dock` and `app:awake`. A click on a
//! notification comes back as `focus = hash`.
//!
//! Every server session, the selected one and those ticking in the
//! background, shares one [`Shared`]: the app-wide settings (one owner, so
//! no session saves over another's), the notifications waiting to post and
//! each session's downloads. A session does its own server's work on each
//! `step` (`session.rs`): Quiet mode's end, its notifications, the native
//! engine's program. Only the selected one draws (`window.rs`): it posts
//! every session's notifications, sums their downloads for the Dock and
//! keeping awake, and watches the folders, which add to it.
//!
//! Messages, writers only: `desktop = { notify = { completed, guard, rule,
//! tracker = bool }, awake = "off" | "downloading" | "seeding", dock = bool,
//! quiet_cap (KiB/s), quiet_minutes (0: until switched off) }`; `quiet =
//! bool`; `watch = { path, save_path, category, start }` or `{ remove =
//! path }`; `engine_automation = { scheduler_enabled, schedule_from_hour,
//! schedule_from_min, schedule_to_hour, schedule_to_min, scheduler_days,
//! alt_dl_limit, alt_up_limit (KiB/s), autorun_enabled, autorun_program,
//! autorun_on_torrent_added_enabled, autorun_on_torrent_added_program,
//! confirm }`.
//!
//! Publishes `desktop = { quiet = { on, until, cap, minutes } }`, and while
//! the Automation page shows also `settings` (notify, awake, dock, watch,
//! confirmed) and `engine` (the preferences above).

// keep-sorted start
#[cfg_attr(not(feature = "native"), allow(dead_code))]
mod autorun;
mod engine;
mod events;
mod quiet;
mod session;
pub(crate) mod settings;
mod watch;
mod window;
// keep-sorted end

use {
    crate::{Provider, qbit::Failure, storage::invalid},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, BTreeSet},
        path::PathBuf,
        sync::{Arc, Mutex, MutexGuard, PoisonError},
        time::Instant,
    },
};

/// What every server session shares.
#[derive(Default)]
pub(crate) struct Shared {
    file: Option<PathBuf>,
    pub(crate) settings: Value,
    /// Notifications from any session, for the selected one to post.
    posts: Vec<Value>,
    /// Each session's downloads, by server, and when it said so.
    activity: BTreeMap<String, (events::Downloads, Instant)>,
}

impl Shared {
    pub(crate) fn save(&self) -> Result<(), Failure> {
        match &self.file {
            Some(file) => crate::profiles::save(file, &self.settings).map_err(|e| invalid(&e)),
            None => Ok(()),
        }
    }

    fn on(&self, kind: &str) -> bool {
        self.settings["notify"][kind] != false
    }
}

#[derive(Default)]
pub(crate) struct Desktop {
    shared: Arc<Mutex<Shared>>,
    pub(crate) engine: Value,
    engine_at: Option<Instant>,
    observer: events::Observer,
    held: Option<bool>,
    watched: Option<Instant>,
    /// Watch-folder files whose add failed for now, and when.
    retry: BTreeMap<PathBuf, Instant>,
    /// What the mod was sent last, so only a change goes.
    dock: Option<Value>,
    awake: Option<bool>,
    /// Torrents a rule is stopping: news once the server says they stopped.
    stopping: BTreeSet<String>,
    quiet: quiet::Record,
}

impl Desktop {
    /// Read `file`, the app-wide settings, unless some session already did.
    fn open(&self, file: PathBuf) {
        let mut shared = self.shared();
        if shared.file.is_none() {
            shared.settings = settings::load(&file).unwrap_or_else(|problem| {
                tracing::warn!("desktop settings: {problem}");
                settings::defaults()
            });
            shared.file = Some(file);
        }
    }

    pub(crate) fn shared(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What every session shares, for the next selected one.
    pub(crate) fn handle(&self) -> Arc<Mutex<Shared>> {
        Arc::clone(&self.shared)
    }

    /// Become the selected session, sharing `shared`: what was sent to the
    /// mod is sent again.
    pub(crate) fn select(&mut self, shared: Arc<Mutex<Shared>>) {
        self.shared = shared;
        self.dock = None;
        self.awake = None;
    }

    /// Take a `sync/maindata` answer in.
    pub(crate) fn observe(&mut self, data: &crate::sync::Maindata, delta: &Value) {
        self.observer.observe(data, delta);
    }

    /// A rule is stopping these torrents.
    pub(crate) fn rule_stopped(&mut self, hashes: &[String]) {
        self.stopping.extend(hashes.iter().cloned());
    }
}

impl Provider {
    /// The topic's `desktop`.
    pub(crate) fn desktop_json(&self) -> Value {
        let shared = self.desktop.shared();
        let quiet = &shared.settings["quiet"];
        let mut out = json!({ "quiet": {
            "on": self.desktop.quiet.on(), "until": self.desktop.quiet.until(),
            "cap": quiet["cap"], "minutes": quiet["minutes"],
        } });
        if self.choice.page == "automation" && shared.settings.is_object() {
            out["settings"] = shared.settings.clone();
            out["engine"] = self.desktop.engine.clone();
        }
        out
    }

    /// Writers' messages. Returns whether it was one.
    pub(crate) fn receive_desktop(&mut self, host: &Handle, message: &Value) -> bool {
        if let Some(server) = message.get("focus_server").and_then(Value::as_str) {
            self.focus_from(host, server, message.get("focus"));
            return true;
        }
        let result = if let Some(change) = message.get("desktop") {
            let mut shared = self.desktop.shared();
            settings::change(&mut shared.settings, change)
                .and_then(|()| shared.save())
                .map(|()| String::new())
        } else if let Some(on) = message.get("quiet").and_then(Value::as_bool) {
            self.quiet(on)
        } else if let Some(request) = message.get("watch") {
            let mut shared = self.desktop.shared();
            settings::watch(&mut shared.settings, request)
                .and_then(|done| shared.save().map(|()| done.to_owned()))
        } else if let Some(input) = message.get("engine_automation") {
            self.engine_automation(input)
        } else {
            return false;
        };
        if result.is_ok() {
            // The draft the mod kept for what was saved goes, and only it.
            let saved = if let Some(input) = message.get("engine_automation") {
                json!({ "engine": input.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()) })
            } else if message.get("watch").is_some() {
                json!("watch")
            } else {
                json!("quiet_cap")
            };
            window::send(host, &json!({ "saved": saved }));
        }
        match result {
            Ok(done) if done.is_empty() => {},
            Ok(done) => self.notify("success", done, String::new()),
            Err(e) => self.notify("error", "Could not apply changes".to_owned(), e.to_string()),
        }
        true
    }
}

impl Provider {
    /// A notification's click: select the server it came from (a parked
    /// session, never a new sign-in), then its torrent.
    fn focus_from(&mut self, host: &Handle, server: &str, hash: Option<&Value>) {
        let current = self.client.as_ref().map(|c| crate::profiles::id(c.url()));
        if current.as_deref() != Some(server) {
            match self.select_parked(server) {
                Some(Ok(_)) => {
                    // As after any switch: the pages that show a server
                    // read the new one.
                    for page in ["servers", "automation"] {
                        host.send(page, moonframe_core::Data::String("reset".into()));
                    }
                },
                Some(Err(e)) => {
                    self.notify(
                        "error",
                        "Could not open that server".to_owned(),
                        e.to_string(),
                    );
                    return;
                },
                // Its session has closed since.
                None => return,
            }
        }
        if let Some(hash) = hash {
            self.receive_json(&json!({ "focus": hash }));
        }
    }
}

#[cfg(all(test, feature = "native"))]
mod native_tests;
#[cfg(test)]
mod tests;
