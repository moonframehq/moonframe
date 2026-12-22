//! Completion rules run on observed downloads. A finished seed appearing
//! on startup, import or recheck is never a new download.
use {
    crate::{
        Provider,
        actions::{self, Action},
        model::{Activity, Torrent},
        profiles,
        qbit::Failure,
        storage::{self, invalid},
        sync::Maindata,
        vpn,
    },
    serde_json::{Value, json},
    std::{
        collections::BTreeSet,
        path::PathBuf,
        time::{Duration, Instant},
    },
};

#[derive(Default)]
pub(crate) struct Automation {
    file: PathBuf,
    state: Value,
    queue_dirty: bool,
    last_stop: Option<Instant>,
    downloading: BTreeSet<String>,
    completed: Vec<String>,
    recent: Vec<String>,
}

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("").trim()
}

fn matches(rule: &Value, t: &Torrent) -> bool {
    let category = text(rule, "category");
    let tag = text(rule, "with_tag");
    rule["enabled"] == true
        && (category.is_empty() || category == t.category)
        && (tag.is_empty() || t.tags.iter().any(|s| s == tag))
        && t.name
            .to_lowercase()
            .contains(&text(rule, "contains").to_lowercase())
}

impl Automation {
    pub(crate) fn open(file: PathBuf) -> Result<Self, String> {
        let state = profiles::load(&file, json!({"rules":[],"seeding":{}}))?;
        if !state["rules"].is_array() || !state["seeding"].is_object() {
            return Err("Invalid completion settings".into());
        }
        Ok(Self {
            file,
            state,
            ..Self::default()
        })
    }

    pub(crate) fn page(&self) -> Value {
        json!({"rules":self.state["rules"],"waiting":self.state["seeding"].as_object().map_or(0,|m|m.len()),"recent":self.recent})
    }

    pub(crate) fn edit(&mut self, v: &Value) -> Result<String, Failure> {
        let name = text(v, "name");
        if name.is_empty() || name.len() > 100 {
            return Err(invalid("Give the rule a short name"));
        }
        let mut state = self.state.clone();
        let rules = state["rules"]
            .as_array_mut()
            .ok_or_else(|| invalid("Open a server first"))?;
        let at = rules.iter().position(|r| r["name"] == name);
        if v["remove"] == true {
            rules.retain(|r| r["name"] != name);
        } else {
            let folder = text(v, "folder");
            if !folder.is_empty() {
                storage::server_folder(folder)?;
            }
            if folder.is_empty()
                && text(v, "tag").is_empty()
                && v["notify"] != true
                && v["seed"] != true
            {
                return Err(invalid("Choose at least one completion action"));
            }
            let mut rule = json!({"name":name,"enabled":v["enabled"]!=false,"notify":v["notify"]==true,"seed":v["seed"]==true});
            for key in ["category", "with_tag", "contains", "tag", "folder"] {
                let value = text(v, key);
                if value.len() > 1024
                    || value.contains(['\n', '\r', '\0'])
                    || (key == "tag" && value.contains(','))
                {
                    return Err(invalid("Check the rule fields and enter one tag"));
                }
                rule[key] = json!(value);
            }
            if let Some(i) = at {
                rules[i] = rule;
            } else if rules.len() < 32 {
                rules.push(rule);
            } else {
                return Err(invalid("Remove a rule first (32 maximum)"));
            }
        }
        if (v["remove"] == true || v["enabled"] == false || v["seed"] != true)
            && let Some(pending) = state["seeding"].as_object_mut()
        {
            pending.retain(|_, entry| entry["rule"] != name);
        }
        profiles::save(&self.file, &state).map_err(|e| invalid(&e))?;
        self.state = state;
        self.queue_dirty = false;
        Ok(if v["remove"] == true {
            "Rule removed"
        } else {
            "Rule saved"
        }
        .into())
    }

    fn save_queue(&mut self, retired: &[String]) -> Result<(), String> {
        if !self.queue_dirty && retired.is_empty() {
            return Ok(());
        }
        // Keep the live queue intact until the replacement is durable.
        let mut next = self.state.clone();
        if let Some(queue) = next["seeding"].as_object_mut() {
            for hash in retired {
                queue.remove(hash);
            }
        }
        profiles::save(&self.file, &next)?;
        self.state = next;
        self.queue_dirty = false;
        Ok(())
    }

    pub(crate) fn baseline(&mut self, data: &Maindata) {
        self.downloading.clear();
        self.completed.clear();
        for (hash, fields) in &data.torrents {
            if matches!(
                fields.get("state").and_then(Value::as_str),
                Some("downloading" | "stalledDL" | "forcedDL")
            ) && fields
                .get("progress")
                .and_then(Value::as_f64)
                .is_some_and(|p| p < 1.0)
            {
                self.downloading.insert(hash.clone());
            }
        }
    }

    pub(crate) fn observe(&mut self, data: &Maindata, delta: &Value) {
        if !self.state["rules"]
            .as_array()
            .is_some_and(|r| !r.is_empty())
        {
            return;
        }
        if delta["full_update"] == true {
            self.baseline(data);
            return;
        }
        for hash in delta["torrents_removed"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            self.downloading.remove(hash);
        }
        for (hash, change) in delta["torrents"].as_object().into_iter().flatten() {
            if change.get("progress").is_none() && change.get("state").is_none() {
                continue;
            }
            let Some(fields) = data.torrents.get(hash) else {
                continue;
            };
            let t = Torrent::from_qbittorrent(hash, fields);
            if t.progress < 1.0 && matches!(t.activity(), Activity::Downloading | Activity::Stalled)
            {
                self.downloading.insert(hash.clone());
            } else if t.progress >= 1.0
                && matches!(
                    t.activity(),
                    Activity::Seeding | Activity::Stopped | Activity::Queued
                )
            {
                if self.downloading.remove(hash) {
                    self.completed.push(hash.clone());
                }
            } else if matches!(t.activity(), Activity::Checking | Activity::Error) {
                self.downloading.remove(hash);
            }
        }
    }
}

impl Provider {
    fn record(&mut self, level: &'static str, line: String) {
        self.automation.recent.insert(0, line.clone());
        self.automation.recent.truncate(10);
        self.notify(level, line, String::new());
    }

    pub(crate) fn automate(&mut self) {
        if !self.connected || self.guard.as_ref().is_some_and(vpn::Guard::holds) {
            return;
        }
        for hash in std::mem::take(&mut self.automation.completed) {
            let Some(fields) = self.data.torrents.get(&hash) else {
                continue;
            };
            let t = Torrent::from_qbittorrent(&hash, fields);
            if t.progress < 1.0 || self.cross_seeds.iter().any(|(id, _)| id == &hash) {
                continue;
            }
            let Some(rule) = self.automation.state["rules"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|r| matches(r, &t))
                .cloned()
            else {
                continue;
            };
            let Some(client) = self.client.as_mut() else {
                continue;
            };
            let folder = text(&rule, "folder");
            let tag = text(&rule, "tag");
            let result = (|| -> Result<(), Failure> {
                if !folder.is_empty() && folder != t.save_path {
                    storage::manage(
                        client,
                        &json!({"kind":"move","hashes":[hash],"value":folder}),
                    )?;
                }
                if !tag.is_empty() {
                    actions::run(client, self.api, &Action::Tags {
                        hashes: vec![hash.clone()],
                        add: vec![tag.to_owned()],
                        remove: vec![],
                    })?;
                }
                Ok(())
            })();
            if let Err(e) = result {
                self.record("error", format!("{} · {e}", t.name));
            }
            if rule["seed"] == true {
                self.automation.state["seeding"][&hash] =
                    json!({"rule":rule["name"],"added":t.added});
                self.automation.queue_dirty = true;
            }
            if rule["notify"] == true {
                self.record("success", format!("Completed · {}", t.name));
            }
        }
        let Some(pending) = self.automation.state["seeding"].as_object() else {
            return;
        };
        if pending.is_empty() {
            return;
        }
        let policies = self.policies.index(&self.data, true);
        let mut stop = Vec::new();
        let mut retired = Vec::new();
        for (hash, entry) in pending {
            let Some(fields) = self.data.torrents.get(hash) else {
                retired.push(hash.clone());
                continue;
            };
            let t = Torrent::from_qbittorrent(hash, fields);
            if entry["added"] != t.added || t.progress < 1.0 || t.activity() == Activity::Stopped {
                retired.push(hash.clone());
            } else if t.activity() == Activity::Seeding && policies.eligible(&t) {
                stop.push(hash.clone());
            }
        }
        if let Err(e) = self.automation.save_queue(&retired) {
            self.record("error", format!("Could not save seeding queue · {e}"));
            return;
        }
        // A batch may only partially succeed. Retire each entry on a later
        // server update confirming the stop, and rate-limit retries.
        if !stop.is_empty()
            && self
                .automation
                .last_stop
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(10))
            && policies.is_current(&self.policies)
        {
            self.automation.last_stop = Some(Instant::now());
            self.desktop.rule_stopped(&stop);
            self.journal
                .because(&stop, "Stopped: its seeding requirement is met");
            self.act(&Action::Stop(stop));
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        crate::{
            Provider,
            automation::{Automation, matches},
            model::Torrent,
            qbit::{Account, Client},
            sync::Maindata,
        },
        serde_json::json,
    };

    #[test]
    fn failed_saves_and_stops_retry_until_the_server_confirms() {
        let file = std::env::temp_dir().join(format!("riptide-queue-{}.json", std::process::id()));
        let mut p = Provider {
            automation: Automation::open(file.clone()).unwrap(),
            client: Some(Client::new(Account {
                url: "http://127.0.0.1:0".into(),
                ..Account::default()
            })),
            connected: true,
            ..Provider::default()
        };
        p.automation
            .edit(&json!({"name":"stop","seed":true}))
            .unwrap();
        for (state, progress) in [("downloading", 0.9), ("uploading", 1.0)] {
            let delta = json!({"torrents":{"ab":{"state":state,"progress":progress,"private":false,"added_on":12}}});
            p.data.apply(&delta);
            p.automation.observe(&p.data, &delta);
        }
        p.automation.file = file.join("blocked");
        p.automate();
        assert_eq!(p.automation.page()["waiting"], 1);
        assert!(p.automation.last_stop.is_none());
        p.automation.file = file.clone();
        p.automate();
        assert!(p.automation.last_stop.is_some());
        assert_eq!(p.automation.page()["waiting"], 1);
        p.automation = Automation::open(file.clone()).unwrap();
        assert_eq!(p.automation.page()["waiting"], 1);
        p.automate();
        assert!(p.automation.last_stop.is_some());
        p.data
            .apply(&json!({"torrents":{"ab":{"state":"stoppedUP"}}}));
        p.automation.file = file.join("blocked");
        p.automate();
        assert_eq!(p.automation.page()["waiting"], 1);
        p.automation.file = file.clone();
        p.automate();
        assert_eq!(p.automation.page()["waiting"], 0);
        assert_eq!(Automation::open(file.clone()).unwrap().page()["waiting"], 0);
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn completion_rules_ignore_existing_seeds_rechecks_and_repeated_updates() {
        let file =
            std::env::temp_dir().join(format!("riptide-completion-{}.json", std::process::id()));
        let mut rules = Automation::open(file.clone()).unwrap();
        assert!(
            rules
                .edit(&json!({"name":"unsafe","folder":"relative"}))
                .is_err()
        );
        let spec =
            json!({"name":"tv","contains":"show","category":"TV","with_tag":"hd","notify":true});
        rules.edit(&spec).unwrap();
        let mut rules = Automation::open(file.clone()).unwrap();
        let mut data = Maindata::default();
        for (state, progress) in [
            ("stalledUP", 1.0),
            ("checkingDL", 0.2),
            ("stalledUP", 1.0),
            ("downloading", 0.9),
            ("uploading", 1.0),
            ("stalledUP", 1.0),
        ] {
            let delta = json!({"torrents":{"hash":{"state":state,"progress":progress,"name":"Show 1","category":"TV","tags":"hd, new"}}});
            data.apply(&delta);
            rules.observe(&data, &delta);
        }
        assert_eq!(rules.completed, ["hash"]);
        let mut torrent = Torrent::from_qbittorrent("hash", &data.torrents["hash"]);
        let rule = &rules.state["rules"][0];
        assert!(matches(rule, &torrent));
        torrent.tags.clear();
        assert!(!matches(rule, &torrent));
        rules.edit(&json!({"name":"tv","remove":true})).unwrap();
        assert_eq!(rules.page()["rules"], json!([]));
        std::fs::remove_file(file).unwrap();
    }
}
