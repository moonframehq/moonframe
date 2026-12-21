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
//! Publishes `desktop = { quiet = { on, until, cap } }`, and while the
//! Automation page shows also `settings` (notify, awake, dock, watch,
//! confirmed) and `engine` (the preferences above).

// keep-sorted start
#[cfg_attr(not(feature = "native"), allow(dead_code))]
mod autorun;
mod engine;
mod events;
mod quiet;
pub(crate) mod settings;
mod watch;
// keep-sorted end

use {
    crate::{Provider, actions, vpn},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        path::PathBuf,
        time::{Duration, Instant},
    },
};

/// How often the watch folders are looked into.
const WATCH: Duration = Duration::from_secs(5);
/// How often the Automation page reads the engine's preferences again.
const ENGINE: Duration = Duration::from_secs(30);
/// The mod that shows what the provider sends the system.
const MOD: &str = "desktop";

#[derive(Default)]
pub(crate) struct Desktop {
    file: Option<PathBuf>,
    pub(crate) settings: Value,
    pub(crate) engine: Value,
    engine_at: Option<Instant>,
    observer: events::Observer,
    held: Option<bool>,
    watched: Option<Instant>,
    /// What the mod was sent last, so only a change goes.
    dock: Option<Value>,
    awake: Option<bool>,
    /// Torrents a rule stopped, for their notification.
    stopped: Vec<String>,
}

impl Desktop {
    fn open(&mut self, file: PathBuf) {
        self.settings = settings::load(&file).unwrap_or_else(|problem| {
            tracing::warn!("desktop settings: {problem}");
            settings::defaults()
        });
        self.file = Some(file);
    }

    pub(crate) fn save(&self) -> Result<(), crate::qbit::Failure> {
        match &self.file {
            Some(file) => {
                crate::profiles::save(file, &self.settings).map_err(|e| crate::storage::invalid(&e))
            },
            None => Ok(()),
        }
    }

    /// Take a `sync/maindata` answer in.
    pub(crate) fn observe(&mut self, data: &crate::sync::Maindata, delta: &Value) {
        self.observer.observe(data, delta);
    }

    /// A rule is stopping these torrents.
    pub(crate) fn rule_stopped(&mut self, hashes: &[String]) {
        self.stopped.extend_from_slice(hashes);
    }

    fn on(&self, kind: &str) -> bool {
        self.settings["notify"][kind] != false
    }
}

impl Provider {
    /// The topic's `desktop`.
    pub(crate) fn desktop_json(&self) -> Value {
        let quiet = &self.desktop.settings["quiet"];
        let mut out = json!({ "quiet": {
            "on": self.quiet_on(), "until": quiet["until"], "cap": quiet["cap"], "minutes": quiet["minutes"],
        } });
        if self.choice.page == "automation" && self.desktop.settings.is_object() {
            out["settings"] = self.desktop.settings.clone();
            out["settings"]["quiet"]["saved"] = Value::Null;
            out["engine"] = self.desktop.engine.clone();
        }
        out
    }

    /// Writers' messages. Returns whether it was one.
    pub(crate) fn receive_desktop(&mut self, host: &Handle, message: &Value) -> bool {
        let result = if let Some(change) = message.get("desktop") {
            settings::change(&mut self.desktop.settings, change)
                .and_then(|()| self.desktop.save())
                .map(|()| String::new())
        } else if let Some(on) = message.get("quiet").and_then(Value::as_bool) {
            self.quiet(on)
        } else if let Some(request) = message.get("watch") {
            settings::watch(&mut self.desktop.settings, request)
                .and_then(|done| self.desktop.save().map(|()| done.to_owned()))
        } else if let Some(input) = message.get("engine_automation") {
            self.engine_automation(input)
        } else {
            return false;
        };
        if result.is_ok() {
            // The draft the mod kept for it goes.
            let saved = if message.get("engine_automation").is_some() {
                "engine"
            } else if message.get("watch").is_some() {
                "watch"
            } else {
                "quiet_cap"
            };
            send(host, &json!({ "saved": saved }));
        }
        match result {
            Ok(done) if done.is_empty() => {},
            Ok(done) => self.notify("success", done, String::new()),
            Err(e) => self.notify("error", "Could not apply changes".to_owned(), e.to_string()),
        }
        true
    }

    pub(crate) fn desktop_tick(&mut self, host: &Handle) {
        if self.desktop.file.is_none() {
            self.desktop
                .open(vpn::file().with_file_name("desktop.json"));
        }
        self.quiet_tick();
        self.watch_folders();
        self.read_engine();
        self.post_events(host);
        self.show_progress(host);
    }

    fn read_engine(&mut self) {
        if self.choice.page != "automation" {
            self.desktop.engine_at = None;
            return;
        }
        if !self.connected
            || self
                .desktop
                .engine_at
                .is_some_and(|at| at.elapsed() < ENGINE)
        {
            return;
        }
        self.desktop.engine_at = Some(Instant::now());
        if let Some(client) = &mut self.client {
            self.desktop.engine = engine::read(client)
                .unwrap_or_else(|failure| json!({ "error": failure.to_string() }));
        }
    }

    fn watch_folders(&mut self) {
        if !self.connected || self.desktop.watched.is_some_and(|at| at.elapsed() < WATCH) {
            return;
        }
        self.desktop.watched = Some(Instant::now());
        let folders = self.desktop.settings["watch"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for folder in folders {
            for file in watch::ready(&folder) {
                let text = |key: &str| folder[key].as_str().unwrap_or("").to_owned();
                // Added as any add is: the guard holds it stopped if need be.
                let added = self.act(&actions::Action::Add(actions::Add {
                    files: vec![file.display().to_string()],
                    category: text("category"),
                    save_path: text("save_path"),
                    stopped: folder["start"] == false,
                    ..actions::Add::default()
                }));
                if !self.connected {
                    return;
                }
                if let Err(problem) = watch::mark(&file, added) {
                    self.notify("error", "Watch folder".to_owned(), problem);
                }
            }
        }
    }

    fn name(&self, hash: &str) -> String {
        self.data
            .torrents
            .get(hash)
            .and_then(|f| f.get("name"))
            .and_then(Value::as_str)
            .unwrap_or(hash)
            .to_owned()
    }

    /// Notify what happened and run the native engine's program.
    fn post_events(&mut self, host: &Handle) {
        let holds = self.guard.as_ref().is_some_and(vpn::Guard::holds);
        let mut posts = Vec::new();
        // A guard holding at launch is news; one that never held is not.
        let before = self.desktop.held.replace(holds);
        if before != Some(holds) && (holds || before.is_some()) && self.desktop.on("guard") {
            posts.push(if holds {
                (
                    "guard".to_owned(),
                    "VPN down: torrents held".to_owned(),
                    "Nothing transfers until the VPN is back.".to_owned(),
                )
            } else {
                (
                    "guard".to_owned(),
                    "VPN back".to_owned(),
                    "Torrents may transfer again.".to_owned(),
                )
            });
        }
        let observer = &mut self.desktop.observer;
        let added = std::mem::take(&mut observer.added);
        let completed = std::mem::take(&mut observer.completed);
        let failing = std::mem::take(&mut observer.started_failing);
        let stopped = std::mem::take(&mut self.desktop.stopped);
        for (kind, list, title) in [
            ("completed", &completed, "Download complete"),
            ("tracker", &failing, "Tracker failing"),
            ("rule", &stopped, "Seeding targets met: stopped"),
        ] {
            if self.desktop.on(kind) {
                posts
                    .extend(list.iter().map(|hash| {
                        (format!("torrent:{hash}"), title.to_owned(), self.name(hash))
                    }));
            }
        }
        for (id, title, body) in posts {
            send(
                host,
                &json!({ "notify": { "id": id, "title": title, "body": body, "replace": true } }),
            );
        }
        #[cfg(feature = "native")]
        if matches!(self.client, Some(crate::qbit::Client::Native(_)))
            && !(added.is_empty() && completed.is_empty())
        {
            self.autorun(&added, &completed);
        }
        #[cfg(not(feature = "native"))]
        let _ = added;
    }

    /// The native engine's program, for each torrent added and completed.
    #[cfg(feature = "native")]
    fn autorun(&mut self, added: &[String], completed: &[String]) {
        let Some(client) = &mut self.client else {
            return;
        };
        let Ok(prefs) = client.get_json("app/preferences") else {
            return;
        };
        let mut problems = Vec::new();
        for (list, enabled, program) in [
            (
                added,
                "autorun_on_torrent_added_enabled",
                "autorun_on_torrent_added_program",
            ),
            (completed, "autorun_enabled", "autorun_program"),
        ] {
            let line = prefs[program].as_str().unwrap_or("");
            if list.is_empty() || prefs[enabled] != true || line.is_empty() {
                continue;
            }
            if !settings::confirmed(&self.desktop.settings, line) {
                problems.push(format!("{line}: not confirmed in Riptide"));
                continue;
            }
            for hash in list {
                let Some(fields) = self.data.torrents.get(hash) else {
                    continue;
                };
                let files = client
                    .get_json(&format!("torrents/files?hash={hash}"))
                    .ok()
                    .and_then(|f| f.as_array().map(Vec::len))
                    .unwrap_or(0);
                let params = autorun::Params::of(hash, fields, files);
                if let Err(problem) = autorun::command(line, &params)
                    .and_then(|(program, args)| autorun::run(&program, &args))
                {
                    problems.push(problem);
                }
            }
        }
        for problem in problems {
            self.notify("error", "The program did not run".to_owned(), problem);
        }
    }

    /// The Dock's progress and badge, and whether to keep awake.
    fn show_progress(&mut self, host: &Handle) {
        let (progress, active) = events::downloads(&self.desktop.observer, &self.data);
        // `app:dock` takes false to clear the bar or the badge.
        let dock = if self.desktop.settings["dock"] == false || !self.connected {
            json!({ "progress": false, "badge": false })
        } else {
            // Whole percents: the Dock is sent a change at most each 1%.
            let percent = progress.map_or(json!(false), |p| json!((p * 100.0).floor() / 100.0));
            let badge = if active > 0 {
                json!(active.to_string())
            } else {
                json!(false)
            };
            json!({ "progress": percent, "badge": badge })
        };
        if self.desktop.dock.as_ref() != Some(&dock) {
            send(host, &json!({ "dock": dock }));
            self.desktop.dock = Some(dock);
        }
        let awake = self.connected
            && match self.desktop.settings["awake"].as_str() {
                Some("downloading") => active > 0,
                Some("seeding") => active > 0 || !self.desktop.observer.seeding.is_empty(),
                _ => false,
            };
        if self.desktop.awake.replace(awake) != Some(awake) {
            send(host, &json!({ "awake": awake }));
        }
    }
}

fn send(host: &Handle, message: &Value) {
    match moonframe_providers::from_json(message) {
        Ok(data) => host.send(MOD, data),
        Err(e) => tracing::warn!("desktop: {e}"),
    }
}

#[cfg(all(test, feature = "native"))]
mod native_tests;
