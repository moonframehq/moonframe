//! What to fix: one list of the problems Riptide knows of, each with a
//! button that fixes it. It reads only what the provider already has (the
//! torrents, the server state, the last library scan, the VPN guard, the
//! feeds) and asks the engine for nothing but the feeds, every few minutes.
//!
//! Publishes `fixes = { count, hidden, list?, more }`: `count` (always) is
//! how many issues show, `hidden` how many are hidden; `list` (only while
//! the Fix page shows) holds up to [`SHOWN`] issues, most urgent first,
//! each `{ id, level (error, warning), icon, title, detail, actions = { {
//! label, action = { msg, to? } } } }`, `to` defaulting to the provider;
//! `more` is how many did not fit.
//!
//! Messages (writers only): `fix_reannounce = id` and `fix_recheck = id`
//! act on the torrents of the issue `id` (the provider keeps their hashes,
//! so a tracker outage over thousands of torrents publishes one id);
//! `fix_hide = id` keeps an issue out of the list until it changes,
//! `fix_unhide = true` shows every hidden one again, and `fix_open_folder =
//! true` opens the default download folder of a local engine. Hidden ids
//! persist per server.

mod collect;
#[cfg(test)]
mod tests;

use {
    crate::{Provider, actions::Action, model::Activity, profiles, qbit::Client, storage},
    serde_json::{Value, json},
    std::{
        collections::BTreeMap,
        path::{Path, PathBuf},
        time::{Duration, Instant},
    },
};

/// How many issues the list publishes at most.
const SHOWN: usize = 200;
/// How often the issues are found again while nothing else asks.
const EVERY: Duration = Duration::from_secs(2);
/// How long a check asked for may take to start before its result is read.
const RECHECK: Duration = Duration::from_secs(10);
/// How often the feeds are read for failures when the RSS page is not
/// open (it reads them itself while open).
const FEEDS: Duration = Duration::from_secs(10 * 60);

/// One problem, and what fixes it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Issue {
    /// Stable across finds: the same problem keeps its id.
    pub id: String,
    /// What the problem is now: a hidden issue shows again when it
    /// changes.
    pub signature: String,
    pub level: &'static str,
    pub icon: &'static str,
    pub title: String,
    pub detail: String,
    pub actions: Vec<Value>,
    /// The torrents it is about, kept here and never published.
    pub hashes: Vec<String>,
}

impl Issue {
    fn json(&self) -> Value {
        json!({
            "id": self.id,
            "level": self.level,
            "icon": self.icon,
            "title": self.title,
            "detail": self.detail,
            "actions": self.actions,
        })
    }
}

#[derive(Default)]
pub(crate) struct Fixes {
    /// Where the hidden ids are kept, one file a server.
    file: Option<PathBuf>,
    /// Hidden issue ids, each with the signature it had when hidden.
    hidden: BTreeMap<String, String>,
    /// Since when each download has been stalled or waiting for metadata.
    since: BTreeMap<String, (Activity, Instant)>,
    /// The failing feeds, and when they were last read.
    feeds: Vec<(String, String)>,
    feeds_at: Option<Instant>,
    /// Checks asked for from a file issue: when, and whether the torrent
    /// was seen checking since.
    rechecks: BTreeMap<String, (Instant, bool)>,
    /// Whether the feeds were read since this server opened.
    feeds_read: bool,
    /// Every issue found last, hidden ones included, and when.
    found: Vec<Issue>,
    at: Option<Instant>,
}

impl Fixes {
    /// The fixes for the server whose hidden ids are kept in `file`.
    pub(crate) fn open(file: PathBuf) -> Self {
        let hidden = profiles::load(&file, json!({}))
            .unwrap_or_else(|problem| {
                tracing::warn!("fixes: {problem}");
                json!({})
            })
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(id, signature)| Some((id.clone(), signature.as_str()?.to_owned())))
            .collect();
        Self {
            file: Some(file),
            hidden,
            ..Self::default()
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let value = Value::Object(
            self.hidden
                .iter()
                .map(|(id, signature)| (id.clone(), json!(signature)))
                .collect(),
        );
        if let Err(problem) = profiles::save(file, &value) {
            tracing::warn!("fixes: {problem}");
        }
    }

    fn shows(&self, issue: &Issue) -> bool {
        self.hidden.get(&issue.id) != Some(&issue.signature)
    }

    /// Forget hidden issues that changed, and those `gone` says are over.
    /// A source still loading (a library never scanned since the start, a
    /// download stalled for less than the wait) keeps its hides.
    fn prune(&mut self, gone: impl Fn(&str) -> bool) {
        let before = self.hidden.len();
        let found = &self.found;
        self.hidden
            .retain(|id, signature| match found.iter().find(|i| &i.id == id) {
                Some(issue) => &issue.signature == signature,
                None => !gone(id),
            });
        if self.hidden.len() != before {
            self.save();
        }
    }

    /// The torrents whose check asked for here is over and found every
    /// piece. A check over that left pieces missing keeps its file issue.
    fn finished_rechecks(&mut self, torrents: &[crate::model::Torrent]) -> Vec<String> {
        let mut done = Vec::new();
        self.rechecks.retain(|hash, (at, seen)| {
            let Some(torrent) = torrents.iter().find(|t| &t.hash == hash) else {
                return false;
            };
            if torrent.activity() == Activity::Checking {
                *seen = true;
                return true;
            }
            // A quick check can start and end between two looks.
            if !*seen && at.elapsed() < RECHECK {
                return true;
            }
            if torrent.progress >= 1.0 && torrent.activity() != Activity::Error {
                done.push(hash.clone());
            }
            false
        });
        done
    }

    /// The topic's `fixes`, the list only when `listed`.
    pub(crate) fn json(&self, listed: bool) -> Value {
        let shown: Vec<&Issue> = self.found.iter().filter(|i| self.shows(i)).collect();
        let count = shown.len();
        let mut out = json!({ "count": count, "hidden": self.found.len() - count });
        if listed {
            out["list"] = shown.iter().take(SHOWN).map(|i| i.json()).collect();
            out["more"] = json!(count.saturating_sub(SHOWN));
        }
        out
    }
}

impl Provider {
    /// Find the issues again when due, every few seconds.
    pub(crate) fn fixes_step(&mut self) {
        self.read_failing_feeds();
        if self.fixes.at.is_some_and(|at| at.elapsed() < EVERY) {
            return;
        }
        self.fixes.at = Some(Instant::now());
        let mut found = Vec::new();
        let name = self.client.as_ref().map_or("qBittorrent", Client::name);
        if !self.connected
            && let Some(error) = &self.error
        {
            found.push(collect::engine(name, error));
        }
        if let Some(guard) = &self.guard
            && guard.holds()
        {
            let state = guard.json();
            found.push(collect::vpn(state["state"].as_str().unwrap_or("")));
        }
        // What an engine that does not answer last said is stale: say only
        // that it does not answer.
        let complete = self.connected && self.data.rid > 0;
        if complete {
            let mut built = self.built.borrow_mut();
            built.update(&self.data);
            let torrents = built.torrents();
            let local = self
                .client
                .as_ref()
                .is_some_and(|c| storage::local(c.url()));
            found.extend(collect::disk(&self.data.server, local));
            found.extend(collect::trackers(&self.data, torrents));
            found.extend(collect::errors(torrents));
            found.extend(collect::files(self.library.issues(), &self.data));
            collect::track(&mut self.fixes.since, torrents);
            for hash in self.fixes.finished_rechecks(torrents) {
                self.library.forget(&hash);
            }
            found.extend(collect::waiting(&self.fixes.since, torrents));
            found.extend(
                self.fixes
                    .feeds
                    .iter()
                    .map(|(path, title)| collect::feed(path, title)),
            );
        }
        self.fixes.found = found;
        let data = &self.data;
        let scanned = self.library.scanned();
        let feeds = self.fixes.feeds_read;
        let since = std::mem::take(&mut self.fixes.since);
        // A stall or a wait for metadata hidden stays hidden while it lasts
        // (its clock starts again after a restart), and goes once over.
        let over = |hash: &str, activity: Activity| {
            complete && since.get(hash).is_none_or(|(a, _)| *a != activity)
        };
        self.fixes.prune(|id| {
            let (kind, rest) = id.split_once(':').unwrap_or((id, ""));
            match kind {
                "engine" | "vpn" => true,
                "disk" | "tracker" | "error" => complete,
                "stalled" => over(rest, Activity::Stalled),
                "metadata" => over(rest, Activity::Metadata),
                "files" => complete && (scanned || !data.torrents.contains_key(rest)),
                "rss" => complete && feeds,
                _ => false,
            }
        });
        self.fixes.since = since;
    }

    /// The feeds: from the RSS page's own read while it shows, else read
    /// every few minutes.
    fn read_failing_feeds(&mut self) {
        if self.choice.page == "rss" {
            if let Some(feeds) = self.rss["feeds"].as_array() {
                self.fixes.feeds = feeds
                    .iter()
                    .filter(|feed| feed["error"] == true)
                    .map(|feed| {
                        let text = |key: &str| feed[key].as_str().unwrap_or("").to_owned();
                        (text("path"), text("title"))
                    })
                    .collect();
                self.fixes.feeds_at = Some(Instant::now());
                self.fixes.feeds_read = true;
            }
            return;
        }
        if !self.connected || self.fixes.feeds_at.is_some_and(|at| at.elapsed() < FEEDS) {
            return;
        }
        self.fixes.feeds_at = Some(Instant::now());
        if let Some(client) = &mut self.client {
            match client.get_json("rss/items?withData=true") {
                Ok(items) => {
                    self.fixes.feeds = collect::feeds(&items);
                    self.fixes.feeds_read = true;
                },
                Err(failure) => tracing::debug!("fixes: feeds: {failure}"),
            }
        }
    }

    /// `fix_reannounce`, `fix_recheck`, `fix_hide`, `fix_unhide` and
    /// `fix_open_folder`. Returns whether it was one of them.
    pub(crate) fn receive_fix(&mut self, message: &Value) -> bool {
        for (key, recheck) in [("fix_reannounce", false), ("fix_recheck", true)] {
            let Some(id) = message.get(key).and_then(Value::as_str) else {
                continue;
            };
            let Some(issue) = self.fixes.found.iter().find(|i| i.id == id) else {
                self.notify(
                    "error",
                    "That problem is gone".to_owned(),
                    "Look at the list again".to_owned(),
                );
                return true;
            };
            let hashes = issue.hashes.clone();
            let action = if recheck {
                Action::Recheck(hashes.clone())
            } else {
                Action::Reannounce(hashes.clone())
            };
            if self.act(&action) && recheck {
                // The scan's rows go only once the check finds every piece.
                let now = Instant::now();
                for hash in hashes {
                    self.fixes.rechecks.insert(hash, (now, false));
                }
            }
            self.refresh();
            return true;
        }
        if let Some(id) = message.get("fix_hide").and_then(Value::as_str) {
            if let Some(issue) = self.fixes.found.iter().find(|i| i.id == id) {
                self.fixes
                    .hidden
                    .insert(issue.id.clone(), issue.signature.clone());
                self.fixes.save();
            }
            return true;
        }
        if message.get("fix_unhide").is_some() {
            self.fixes.hidden.clear();
            self.fixes.save();
            return true;
        }
        if message.get("fix_open_folder").is_some() {
            if let Err(problem) = self.open_download_folder() {
                self.notify("error", "Could not open the folder".to_owned(), problem);
            }
            return true;
        }
        false
    }

    /// Open the engine's default download folder, when it is on this
    /// computer.
    fn open_download_folder(&mut self) -> Result<(), String> {
        let client = self
            .client
            .as_mut()
            .filter(|_| self.connected)
            .ok_or("Connect first")?;
        if !storage::local(client.url()) {
            return Err("The download folder is on another computer".to_owned());
        }
        let preferences = client
            .get_json("app/preferences")
            .map_err(|e| e.to_string())?;
        let path = preferences["save_path"]
            .as_str()
            .ok_or("No download folder")?;
        storage::folder(path).map_err(|e| e.to_string())?;
        if !Path::new(path).is_dir() {
            return Err("Download folder not found".to_owned());
        }
        let command = if cfg!(target_os = "macos") {
            "open"
        } else if cfg!(windows) {
            "explorer"
        } else {
            "xdg-open"
        };
        std::process::Command::new(command)
            .arg(path)
            .spawn()
            .map(drop)
            .map_err(|e| e.to_string())
    }

    /// Hidden ids for the server `url`, beside its other files.
    pub(crate) fn open_fixes(&mut self, guard_file: &Path, url: &str) {
        self.fixes =
            Fixes::open(guard_file.with_file_name(format!("fixes-{}.json", profiles::id(url))));
    }
}
