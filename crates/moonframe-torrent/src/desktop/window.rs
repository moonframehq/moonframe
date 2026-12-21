//! What only the selected session does, each tick: post every session's
//! notifications, show the downloads of every server on the Dock and keep
//! the computer awake for them, watch the folders (what they hold is added
//! to the selected server) and read the engine's preferences while the
//! Automation page shows.

use {
    super::{engine, events::Downloads, watch},
    crate::{Provider, actions, tools},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{
        mem,
        time::{Duration, Instant},
    },
};

/// How often the watch folders are looked into.
const WATCH: Duration = Duration::from_secs(5);
/// How long a watched file whose add failed for now waits to be tried again.
const RETRY: Duration = Duration::from_secs(60);
/// How often the Automation page reads the engine's preferences again.
const ENGINE: Duration = Duration::from_secs(30);
/// A session that has not said how its downloads stand for this long has
/// gone: its downloads no longer count.
const STALE: Duration = Duration::from_secs(10);
/// The mod that shows what the provider sends the system.
const MOD: &str = "desktop";

pub(super) fn send(host: &Handle, message: &Value) {
    match moonframe_providers::from_json(message) {
        Ok(data) => host.send(MOD, data),
        Err(e) => tracing::warn!("desktop: {e}"),
    }
}

impl Provider {
    pub(crate) fn desktop_tick(&mut self, host: &Handle) {
        self.watch_folders();
        self.read_engine();
        let (posts, all, settings) = {
            let mut shared = self.desktop.shared();
            shared.activity.retain(|_, (_, at)| at.elapsed() < STALE);
            let all = shared
                .activity
                .values()
                .fold(Downloads::default(), |sum, (d, _)| sum.add(d));
            let settings = (
                shared.settings["dock"] != false,
                shared.settings["awake"].clone(),
            );
            (mem::take(&mut shared.posts), all, settings)
        };
        for post in posts {
            send(host, &json!({ "notify": post }));
        }
        self.show_progress(host, &all, settings);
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
        self.desktop
            .retry
            .retain(|file, at| at.elapsed() < RETRY && file.exists());
        let folders = self.desktop.shared().settings["watch"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        for folder in folders {
            for file in watch::ready(&folder) {
                if self.desktop.retry.contains_key(&file) {
                    continue;
                }
                let path = file.display().to_string();
                // Never read whole what cannot be a .torrent.
                let hashes = if watch::too_large(&file) {
                    Vec::new()
                } else {
                    tools::hashes(std::slice::from_ref(&path))
                };
                let done = if hashes.is_empty() {
                    // Not a torrent: no retry makes it one.
                    Some(false)
                } else if hashes.iter().all(|h| self.data.torrents.contains_key(h)) {
                    Some(true)
                } else {
                    let text = |key: &str| folder[key].as_str().unwrap_or("").to_owned();
                    // Added as any add is: the guard holds it stopped if need be.
                    self.act(&actions::Action::Add(actions::Add {
                        files: vec![path],
                        category: text("category"),
                        save_path: text("save_path"),
                        stopped: folder["start"] == false,
                        ..actions::Add::default()
                    }))
                    .then_some(true)
                };
                match done {
                    Some(added) => {
                        if let Err(problem) = watch::mark(&file, added) {
                            self.notify("error", "Watch folder".to_owned(), problem);
                        }
                    },
                    // A refusal or a timeout may pass: the file stays, and
                    // is tried again later.
                    None => {
                        self.desktop.retry.insert(file, Instant::now());
                    },
                }
                if !self.connected {
                    return;
                }
            }
        }
    }

    /// The Dock's progress and badge, and whether to keep awake.
    fn show_progress(&mut self, host: &Handle, all: &Downloads, (dock_on, awake): (bool, Value)) {
        // `app:dock` takes false to clear the bar or the badge.
        let dock = if dock_on && all.active > 0 {
            // Whole percents: the Dock is sent a change at most each 1%.
            let percent = (all.fraction() * 100.0).floor() / 100.0;
            json!({ "progress": percent, "badge": all.active.to_string() })
        } else {
            json!({ "progress": false, "badge": false })
        };
        if self.desktop.dock.as_ref() != Some(&dock) {
            send(host, &json!({ "dock": dock }));
            self.desktop.dock = Some(dock);
        }
        let hold = match awake.as_str() {
            Some("downloading") => all.active > 0,
            Some("seeding") => all.active > 0 || all.seeding,
            _ => false,
        };
        if self.desktop.awake.replace(hold) != Some(hold) {
            send(host, &json!({ "awake": hold }));
        }
    }
}
