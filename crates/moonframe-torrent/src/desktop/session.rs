//! What each server session does on every `step`, selected or ticking in
//! the background: end Quiet mode on time, turn what happened into
//! notifications for the selected session to post, run the native engine's
//! program, and say how its downloads stand.

use {
    super::{events, quiet},
    crate::{Provider, vpn},
    serde_json::{Value, json},
    std::{mem, time::Instant},
};

impl Provider {
    pub(crate) fn desktop_step(&mut self) {
        let Some(url) = self.client.as_ref().map(|c| c.url().to_owned()) else {
            return;
        };
        let settings = {
            let mut shared = self.desktop.shared();
            if shared.file.is_none() {
                drop(shared);
                self.desktop
                    .open(vpn::file().with_file_name("desktop.json"));
                shared = self.desktop.shared();
            }
            shared.file.clone()
        };
        if self.desktop.quiet.url != url
            && let Some(settings) = settings
        {
            self.desktop.quiet = quiet::Record::open(&settings, &url);
        }
        self.quiet_tick();
        self.post_events(&url);
        let downloads = events::downloads(&self.desktop.observer, &self.data);
        let mut shared = self.desktop.shared();
        if self.connected {
            shared.activity.insert(url, (downloads, Instant::now()));
        } else {
            shared.activity.remove(&url);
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

    /// Queue what happened, and run the native engine's program.
    fn post_events(&mut self, url: &str) {
        let holds = self.guard.as_ref().is_some_and(vpn::Guard::holds);
        let mut posts = Vec::new();
        // A guard holding at launch is news; one that never held is not.
        let before = self.desktop.held.replace(holds);
        if before != Some(holds) && (holds || before.is_some()) {
            posts.push(if holds {
                (
                    "guard",
                    "guard".to_owned(),
                    "VPN down: torrents held",
                    "Nothing transfers until the VPN is back.".to_owned(),
                )
            } else {
                (
                    "guard",
                    "guard".to_owned(),
                    "VPN back",
                    "Torrents may transfer again.".to_owned(),
                )
            });
        }
        let observer = &mut self.desktop.observer;
        let added = mem::take(&mut observer.added);
        let completed = mem::take(&mut observer.completed);
        let failing = mem::take(&mut observer.started_failing);
        // Only a stop the server confirmed is news.
        let stopping = &mut self.desktop.stopping;
        let stopped: Vec<String> = mem::take(&mut observer.stopped)
            .into_iter()
            .filter(|hash| stopping.remove(hash))
            .collect();
        stopping.retain(|hash| self.data.torrents.contains_key(hash));
        for (kind, list, title) in [
            ("completed", &completed, "Download complete"),
            ("tracker", &failing, "Tracker failing"),
            ("rule", &stopped, "Seeding targets met: stopped"),
        ] {
            posts.extend(
                // The server goes with it: a click selects that server.
                list.iter().map(|hash| {
                    let id = format!("torrent:{}:{hash}", crate::profiles::id(url));
                    (kind, id, title, self.name(hash))
                }),
            );
        }
        if !posts.is_empty() {
            let mut shared = self.desktop.shared();
            for (kind, id, title, body) in posts {
                if shared.on(kind) {
                    let post = json!({ "id": id, "title": title, "body": body, "replace": true });
                    shared.posts.push(post);
                }
            }
            // A session nobody posts for must not grow without end.
            let excess = shared.posts.len().saturating_sub(50);
            shared.posts.drain(..excess);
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
        use super::{autorun, settings};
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
            let confirmed = settings::confirmed(&self.desktop.shared().settings, line);
            if !confirmed {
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
}
