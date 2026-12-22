//! Pause everything, and resume what ran. `pause_all = true` stops every
//! running torrent and remembers which, as the VPN guard's kill switch does
//! (it finds them with the same [`running`]); `resume_all = true` starts
//! those again, and only those. Torrents the guard holds stopped count as
//! running: paused by hand, they stay stopped when the VPN comes back,
//! until resumed. The list is kept per server in a JSON file beside the
//! guard's, so a relaunch neither forgets it nor starts anything by
//! itself. While the guard holds, nothing resumes.

use {
    crate::{
        Provider,
        actions::{self, Action},
        qbit::Failure,
        sync::Maindata,
        vpn,
    },
    serde_json::{Value, json},
    std::{fs, path::PathBuf},
};

/// The torrents paused by hand, to start again on `resume_all`.
#[derive(Default)]
pub(crate) struct Pause {
    /// Where the list is kept; empty keeps it in memory only (tests).
    file: PathBuf,
    held: Vec<String>,
}

impl Pause {
    /// The list kept in `file`, or none when it is missing or unreadable.
    pub(crate) fn open(file: PathBuf) -> Self {
        let held = fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|value| value.get("paused").cloned())
            .and_then(|list| serde_json::from_value::<Vec<String>>(list).ok())
            .unwrap_or_default();
        Self { file, held }
    }

    /// How many torrents wait to be resumed.
    pub(crate) fn count(&self) -> usize {
        self.held.len()
    }

    /// Remember `hashes` too.
    fn hold(&mut self, hashes: &[String]) {
        for hash in hashes {
            if !self.held.contains(hash) {
                self.held.push(hash.clone());
            }
        }
        self.save();
    }

    fn save(&self) {
        if self.file.as_os_str().is_empty() {
            return;
        }
        let text = json!({ "paused": self.held }).to_string();
        let temporary = self.file.with_extension("json.tmp");
        let written = self
            .file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&temporary, text))
            .and_then(|()| fs::rename(&temporary, &self.file));
        if let Err(error) = written {
            tracing::warn!("Could not keep the paused torrents: {error}");
        }
    }
}

/// The torrents that run (neither stopped nor paused), by hash.
pub(crate) fn running(data: &Maindata) -> Vec<String> {
    data.torrents
        .iter()
        .filter(|(_, fields)| {
            let state = fields.get("state").and_then(Value::as_str).unwrap_or("");
            !state.starts_with("stopped") && !state.starts_with("paused")
        })
        .map(|(hash, _)| hash.clone())
        .collect()
}

impl Provider {
    /// `pause_all = true` or `resume_all = true`. Returns whether it was
    /// one.
    pub(crate) fn pause_request(&mut self, message: &Value) -> bool {
        if message.get("pause_all").is_some() {
            self.pause_all();
        } else if message.get("resume_all").is_some() {
            self.resume_all();
        } else {
            return false;
        }
        true
    }

    fn pause_all(&mut self) {
        let running = running(&self.data);
        // What the guard holds stopped is paused too: it must not start
        // when the VPN is back.
        let held = self
            .guard
            .as_ref()
            .map(|guard| guard.config.stopped.clone())
            .unwrap_or_default();
        if running.is_empty() && held.is_empty() {
            self.acknowledge(&json!({ "pause_all": true }));
            self.notify("success", "Nothing runs".to_owned(), String::new());
            return;
        }
        if !running.is_empty()
            && let Err(failure) = self.run(&Action::Stop(running.clone()))
        {
            self.notify("error", "Could not pause".to_owned(), failure.to_string());
            return;
        }
        if let Some(guard) = &mut self.guard {
            guard.forget(&held);
        }
        self.pause.hold(&running);
        self.pause.hold(&held);
        self.acknowledge(&json!({ "pause_all": true }));
        let count = running.len() + held.iter().filter(|h| !running.contains(h)).count();
        self.notify(
            "success",
            format!("Paused {}", torrents(count)),
            "Resume what ran starts them again".to_owned(),
        );
    }

    fn resume_all(&mut self) {
        if self.guard.as_ref().is_some_and(vpn::Guard::holds) {
            self.notify(
                "error",
                "The VPN is down".to_owned(),
                "Torrents stay stopped until it is back".to_owned(),
            );
            return;
        }
        // Only a server that answers tells which torrents were removed
        // since: until then the list stays as it is.
        if !self.connected || self.client.is_none() {
            self.notify(
                "error",
                "Could not resume".to_owned(),
                "Not connected: the paused torrents are kept until it is".to_owned(),
            );
            return;
        }
        // A torrent removed since is not asked for.
        let hashes: Vec<String> = self
            .pause
            .held
            .iter()
            .filter(|hash| self.data.torrents.contains_key(*hash))
            .cloned()
            .collect();
        if !hashes.is_empty()
            && let Err(failure) = self.run(&Action::Start(hashes.clone()))
        {
            self.notify("error", "Could not resume".to_owned(), failure.to_string());
            return;
        }
        self.pause.held.clear();
        self.pause.save();
        self.acknowledge(&json!({ "resume_all": true }));
        if hashes.is_empty() {
            self.notify("success", "Nothing to resume".to_owned(), String::new());
        } else {
            self.notify(
                "success",
                format!("Resumed {}", torrents(hashes.len())),
                String::new(),
            );
        }
    }

    fn run(&mut self, action: &Action) -> Result<String, Failure> {
        match &mut self.client {
            Some(client) if self.connected => actions::run(client, self.api, action),
            _ => Err(Failure::Network("not connected".to_owned())),
        }
    }
}

fn torrents(count: usize) -> String {
    if count == 1 {
        "1 torrent".to_owned()
    } else {
        format!("{count} torrents")
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use {super::*, std::env};

    fn data(states: &[(&str, &str)]) -> Maindata {
        let mut data = Maindata::default();
        let torrents: serde_json::Map<String, Value> = states
            .iter()
            .map(|(hash, state)| ((*hash).to_owned(), json!({ "name": hash, "state": state })))
            .collect();
        data.apply(&json!({ "rid": 1, "full_update": true, "torrents": torrents }));
        data
    }

    #[test]
    fn running_leaves_out_stopped_and_paused_torrents() {
        let data = data(&[
            ("a", "uploading"),
            ("b", "stoppedUP"),
            ("c", "pausedDL"),
            ("d", "stalledUP"),
        ]);
        let mut found = running(&data);
        found.sort();
        assert_eq!(found, ["a", "d"]);
    }

    #[test]
    fn the_paused_list_outlives_a_relaunch() {
        let file = env::temp_dir().join(format!("riptide-paused-{}.json", std::process::id()));
        let mut pause = Pause::open(file.clone());
        pause.hold(&["a".to_owned(), "b".to_owned()]);
        pause.hold(&["b".to_owned()]);
        assert_eq!(Pause::open(file.clone()).held, ["a", "b"]);
        let _ = fs::remove_file(file);
    }

    #[test]
    fn pausing_without_an_engine_keeps_nothing_and_says_why() {
        let mut provider = Provider {
            data: data(&[("a", "uploading")]),
            ..Provider::default()
        };
        assert!(provider.pause_request(&json!({ "pause_all": true })));
        assert_eq!(provider.pause.count(), 0);
        assert_eq!(provider.notices.last().unwrap().title, "Could not pause");
    }

    #[test]
    fn resuming_while_the_guard_holds_starts_nothing() {
        let file = env::temp_dir().join(format!("riptide-pause-vpn-{}.json", std::process::id()));
        let mut guard = vpn::Guard::new(file.clone(), "native").unwrap();
        guard.config.enabled = true;
        let mut provider = Provider {
            data: data(&[("a", "stoppedUP")]),
            guard: Some(guard),
            ..Provider::default()
        };
        provider.pause.hold(&["a".to_owned()]);
        assert!(provider.pause_request(&json!({ "resume_all": true })));
        assert_eq!(provider.pause.count(), 1);
        assert_eq!(provider.notices.last().unwrap().title, "The VPN is down");
        let _ = fs::remove_file(file);
    }

    #[test]
    fn riptide_draws_the_palette_its_shortcuts_and_its_question() {
        let mut provider = Provider {
            data: data(&[("a", "uploading"), ("b", "stoppedUP")]),
            connected: true,
            ..Provider::default()
        };
        provider.pause.hold(&["b".to_owned()]);
        // The shell (main.luau) draws the palette, as the app loads it.
        let mut app = crate::bench::workspace();
        app.set_host("torrent", provider.changed().unwrap().unwrap());
        for message in [
            json!("palette"),
            json!({ "run": "tab-general" }),
            json!("palette"),
            json!({ "run": "stop" }),
            json!("confirm-close"),
            json!({ "run": "filter:status:" }),
            json!({ "run": "torrent:a" }),
            json!({ "run": "page-rss" }),
            json!("shortcuts"),
            json!("keys-close"),
            json!({ "run": "resume-all" }),
            json!({ "topic": "provider/torrent", "value": { "acted": { "seq": 1, "kind": "stop" } } }),
            json!({ "run": "stop" }),
            json!({ "topic": "provider/torrent", "value": { "acted": { "seq": 2, "kind": "stop" } } }),
        ] {
            app.send(
                "test",
                "shell",
                moonframe_providers::from_json(&message).unwrap(),
            );
            assert!(app.problems().is_empty(), "{message}: {:?}", app.problems());
        }
        let published = provider.published();
        crate::tests::draw_riptide("toolbar", &published, &[json!("find"), json!("find")]);
    }

    #[test]
    fn resuming_offline_keeps_the_paused_list() {
        let mut provider = Provider::default();
        provider.pause.hold(&["a".to_owned()]);
        assert!(provider.pause_request(&json!({ "resume_all": true })));
        assert_eq!(provider.pause.count(), 1);
        assert_eq!(provider.notices.last().unwrap().title, "Could not resume");
    }

    #[test]
    fn pausing_takes_over_what_the_guard_holds() {
        let file = env::temp_dir().join(format!("riptide-pause-held-{}.json", std::process::id()));
        let mut guard = vpn::Guard::new(file.clone(), "native").unwrap();
        guard.config.stopped = vec!["a".to_owned()];
        let mut provider = Provider {
            data: data(&[("a", "stoppedUP")]),
            guard: Some(guard),
            ..Provider::default()
        };
        provider.pause_request(&json!({ "pause_all": true }));
        assert_eq!(provider.pause.held, ["a"]);
        assert!(provider.guard.as_ref().unwrap().config.stopped.is_empty());
        assert_eq!(provider.notices.last().unwrap().title, "Paused 1 torrent");
        let _ = fs::remove_file(file);
    }
}
