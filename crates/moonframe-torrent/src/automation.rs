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
    std::{collections::BTreeSet, path::PathBuf},
};

#[derive(Default)]
pub(crate) struct Automation {
    file: PathBuf,
    state: Value,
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
                storage::folder(folder)?;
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
        Ok(if v["remove"] == true {
            "Rule removed"
        } else {
            "Rule saved"
        }
        .into())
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
        let mut changed = false;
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
                continue;
            }
            if rule["seed"] == true {
                self.automation.state["seeding"][&hash] =
                    json!({"rule":rule["name"],"added":t.added});
                changed = true;
            }
            if rule["notify"] == true {
                self.record("success", format!("Completed · {}", t.name));
            }
        }
        if !self.automation.state["seeding"]
            .as_object()
            .is_some_and(|m| !m.is_empty())
        {
            return;
        }
        let policies = self.policies.index(&self.data, true);
        let mut stop = Vec::new();
        if let Some(pending) = self.automation.state["seeding"].as_object_mut() {
            let count = pending.len();
            pending.retain(|hash, entry| {
                let Some(fields) = self.data.torrents.get(hash) else {
                    return false;
                };
                let t = Torrent::from_qbittorrent(hash, fields);
                if entry["added"] != t.added
                    || t.progress < 1.0
                    || t.activity() == Activity::Stopped
                {
                    return false;
                }
                if t.activity() == Activity::Seeding && policies.eligible(&t) {
                    stop.push(hash.clone());
                    return false;
                }
                true
            });
            changed |= count != pending.len();
        }
        if changed && let Err(e) = profiles::save(&self.automation.file, &self.automation.state) {
            self.record("error", format!("Could not save seeding queue · {e}"));
            return;
        }
        if !stop.is_empty() {
            self.act(&Action::Stop(stop));
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        crate::{
            automation::{Automation, matches},
            model::Torrent,
            sync::Maindata,
        },
        serde_json::json,
    };

    #[test]
    fn completion_rules_ignore_existing_seeds_rechecks_and_repeated_updates() {
        let file = std::env::temp_dir().join(format!("riptide-rules-{}.json", std::process::id()));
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
