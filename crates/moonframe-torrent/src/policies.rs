//! Local seeding estimates. Multiple announce URLs for one host count once,
//! and every private tracker on a torrent must be satisfied.

pub(crate) mod share;

use {
    crate::{
        Provider, format,
        model::{Activity, Status, Torrent},
        sync::Maindata,
        vpn,
    },
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, BTreeSet},
        fs,
        path::Path,
        sync::{Arc, Mutex},
    },
};

#[derive(Clone, Copy)]
struct Rule {
    ratio: f64,
    hours: u32,
    both: bool,
    freeleech: bool,
}

impl Default for Rule {
    fn default() -> Self {
        Self {
            ratio: 1.0,
            hours: 72,
            both: false,
            freeleech: false,
        }
    }
}

impl Rule {
    fn parse(value: &Value) -> Result<Self, String> {
        let Some(ratio) = value["ratio"]
            .as_f64()
            .filter(|v| (0.0..=9999.0).contains(v))
        else {
            return Err("Enter a ratio from 0 to 9999".into());
        };
        let Some(hours) = crate::gate::whole(&value["hours"]).filter(|n| *n <= 87600) else {
            return Err("Enter whole hours from 0 to 87600".into());
        };
        let freeleech = value["freeleech"] == true;
        if hours == 0 && (ratio == 0.0 || freeleech) {
            return Err("Set a seed time for time-only or freeleech rules".into());
        }
        Ok(Self {
            ratio,
            hours,
            both: value["both"] == true,
            freeleech,
        })
    }

    fn json(self) -> Value {
        json!({"ratio":self.ratio,"hours":self.hours,"both":self.both,"freeleech":self.freeleech})
    }

    fn target(self, free: bool) -> String {
        let ratio = format!("{}×", self.ratio);
        let time = format!("{}h", self.hours);
        if free {
            format!("{time} · freeleech")
        } else if self.ratio == 0.0 {
            time
        } else if self.hours == 0 {
            ratio
        } else {
            format!(
                "{ratio} {} {time}",
                if self.both {
                    "and"
                } else {
                    "or"
                }
            )
        }
    }

    fn free(self, t: &Torrent) -> bool {
        self.freeleech
            && t.tags
                .iter()
                .any(|tag| tag.eq_ignore_ascii_case("freeleech"))
    }

    fn remaining(self, t: &Torrent) -> i64 {
        (i64::from(self.hours) * 3600 - t.seeding_time.max(0)).max(0)
    }

    fn unmet(self, t: &Torrent) -> bool {
        let time = self.remaining(t) > 0;
        let ratio = t.ratio < self.ratio;
        if self.free(t) || self.ratio == 0.0 {
            time
        } else if self.hours == 0 {
            ratio
        } else if self.both {
            ratio || time
        } else {
            ratio && time
        }
    }
}

// Only the foreground session edits rules. All servers take an immutable
// snapshot for each pass, without holding a lock during disk or network I/O.
#[derive(Clone, Default)]
pub(crate) struct Policies(Arc<Mutex<Arc<RuleSet>>>);

#[derive(Default)]
struct RuleSet {
    rules: BTreeMap<String, Rule>,
    problem: Option<String>,
}

fn host(url: &str) -> Option<String> {
    let name = format::tracker_name(url);
    (!name.is_empty()
        && !name.contains(['/', '?', '#', '@', '\\'])
        && !name.chars().any(char::is_whitespace))
    .then_some(name)
}

impl Policies {
    fn new(rules: RuleSet) -> Self {
        Self(Arc::new(Mutex::new(Arc::new(rules))))
    }

    fn snapshot(&self) -> Arc<RuleSet> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn load(path: &Path) -> Result<Self, String> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.to_string()),
        };
        let values: BTreeMap<String, Value> =
            serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let mut result = RuleSet::default();
        for (name, value) in values {
            result.rules.insert(name, Rule::parse(&value)?);
        }
        Ok(Self::new(result))
    }

    pub(crate) fn open() -> Self {
        Self::load(&vpn::file().with_file_name("riptide-rules.json")).unwrap_or_else(|problem| {
            Self::new(RuleSet {
                problem: Some(problem),
                ..RuleSet::default()
            })
        })
    }

    fn save(&mut self, path: &Path, data: &Maindata, value: &Value) -> Result<(), String> {
        let current = self.snapshot();
        if current.problem.is_some() {
            return Err("Repair riptide-rules.json and restart before editing rules".into());
        }
        let name = value["host"].as_str().unwrap_or_default();
        if !data
            .trackers
            .keys()
            .map(String::as_str)
            .chain(
                data.torrents
                    .values()
                    .filter_map(|t| t.get("tracker")?.as_str()),
            )
            .any(|url| host(url).as_deref() == Some(name))
        {
            return Err("This tracker is no longer in the library".into());
        }
        let mut rules = current.rules.clone();
        if value["reset"] == true {
            rules.remove(name);
        } else {
            rules.insert(name.to_owned(), Rule::parse(value)?);
        }
        let values: BTreeMap<_, _> = rules.iter().map(|(k, v)| (k, v.json())).collect();
        crate::profiles::save(path, &json!(values))?;
        *self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(RuleSet {
            rules,
            problem: None,
        });
        Ok(())
    }

    pub(crate) fn index<'a>(&self, data: &'a Maindata, dashboard: bool) -> Index<'a> {
        let mut index = Index {
            policies: self.snapshot(),
            hosts: BTreeMap::new(),
        };
        if dashboard || !index.policies.rules.is_empty() {
            for (url, hashes) in &data.trackers {
                if let Some(name) = host(url) {
                    for hash in hashes {
                        index.hosts.entry(hash).or_default().insert(name.clone());
                    }
                }
            }
            for (hash, fields) in &data.torrents {
                if let Some(name) = fields.get("tracker").and_then(Value::as_str).and_then(host) {
                    index.hosts.entry(hash).or_default().insert(name);
                }
            }
        }
        index
    }
}

pub(crate) struct Index<'a> {
    policies: Arc<RuleSet>,
    hosts: BTreeMap<&'a str, BTreeSet<String>>,
}

impl Index<'_> {
    pub(crate) fn is_current(&self, policies: &Policies) -> bool {
        Arc::ptr_eq(&self.policies, &policies.snapshot())
    }

    fn rule(&self, name: &str) -> Rule {
        self.policies.rules.get(name).copied().unwrap_or_default()
    }

    pub(crate) fn tracker_names(&self, hash: &str) -> String {
        self.hosts
            .get(hash)
            .into_iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    }

    pub(crate) fn risk(&self, t: &Torrent) -> bool {
        if t.private == Some(false) {
            return false;
        }
        let Some(hosts) = self.hosts.get(t.hash.as_str()) else {
            return t.private == Some(true) && Rule::default().unmet(t);
        };
        hosts.iter().any(|h| {
            (t.private == Some(true) || self.policies.rules.contains_key(h))
                && self.rule(h).unmet(t)
        })
    }

    pub(crate) fn eligible(&self, t: &Torrent) -> bool {
        t.private.is_some()
            && self.policies.problem.is_none()
            && t.progress >= 1.0
            && !t.tracker_error
            && !t.tracker_warning
            && !self.risk(t)
            && !matches!(
                t.activity(),
                Activity::Checking | Activity::Error | Activity::Metadata | Activity::Unknown
            )
    }

    pub(crate) fn page(&self, all: &[Torrent], choice: &crate::view::Choice) -> Value {
        const LIMIT: usize = 100;
        let mut counts = BTreeMap::<&str, usize>::new();
        let mut chosen = Vec::new();
        let mut hosts: BTreeMap<&str, Vec<&Torrent>> = BTreeMap::new();
        let mut review = Vec::new();
        for t in all {
            let names = self.hosts.get(t.hash.as_str());
            for h in names.into_iter().flatten() {
                hosts.entry(h).or_default().push(t);
            }
            let risk = self.risk(t);
            let error = t.tracker_error || t.tracker_warning;
            let inactive = matches!(
                t.activity(),
                Activity::Stopped | Activity::Error | Activity::Queued | Activity::Stalled
            );
            let eligible = self.eligible(t);
            for (group, include) in [
                ("risk", risk),
                ("error", error),
                ("inactive", inactive),
                ("eligible", eligible),
            ] {
                let n = counts.entry(group).or_default();
                if include {
                    *n += 1;
                    if group == choice.review {
                        chosen.push((t, risk));
                    }
                }
            }
        }
        counts.insert("trackers", hosts.len());
        let count = counts
            .get(choice.review.as_str())
            .copied()
            .unwrap_or_default();
        let offset = choice.offset.min(count.saturating_sub(1)) / LIMIT * LIMIT;
        for (t, risk) in chosen.into_iter().skip(offset).take(LIMIT) {
            let names = self.hosts.get(t.hash.as_str());
            let mut targets = Vec::new();
            let mut left = 0;
            if t.private != Some(false) {
                for h in names
                    .into_iter()
                    .flatten()
                    .map(String::as_str)
                    .chain(names.is_none().then_some("Default"))
                {
                    let rule = self.rule(h);
                    if t.private.is_none() && !self.policies.rules.contains_key(h) {
                        continue;
                    }
                    if !risk || rule.unmet(t) {
                        targets.push(format!("{h} · {}", rule.target(rule.free(t))));
                        if risk {
                            left = left.max(rule.remaining(t));
                        }
                    }
                }
            }
            let detail = if targets.is_empty() {
                self.tracker_names(&t.hash)
            } else {
                targets.join(", ")
            };
            let status = if t.tracker_warning && !t.tracker_error {
                "Tracker warning"
            } else {
                t.look().0
            };
            let remaining = if left > 0 {
                format::duration(left)
            } else if risk {
                "Ratio due".to_owned()
            } else {
                "—".to_owned()
            };
            review.push(json!({
                "id": t.hash, "name": t.name, "status": status, "target": detail,
                "ratio": format::ratio(t.ratio), "seeded": format::duration(t.seeding_time),
                "left": remaining, "limit": self.share_note(t),
            }));
        }
        let mut rows = Vec::new();
        if choice.review == "trackers" {
            for (name, torrents) in hosts {
                let uploaded: i64 = torrents.iter().map(|t| t.uploaded).sum();
                let downloaded: i64 = torrents.iter().map(|t| t.downloaded).sum();
                let size: i64 = torrents.iter().map(|t| t.size).sum();
                #[allow(clippy::cast_precision_loss)]
                let ratio = uploaded as f64 / downloaded.max(size).max(1) as f64;
                let rule = self.rule(name);
                let row = json!({
                    "id": name, "private": torrents.iter().all(|t| t.private == Some(true)),
                    "torrents": torrents.len(),
                    "seeding": torrents.iter().filter(|t| t.in_status(Status::Seeding)).count(),
                    "errors": torrents.iter().filter(|t| t.tracker_error || t.tracker_warning).count(),
                    "uploaded": format::size(uploaded), "ratio": format::ratio(ratio),
                    "rule": rule.json(), "target": rule.target(false),
                    "custom": self.policies.rules.contains_key(name),
                });
                rows.push((uploaded, row));
            }
            rows.sort_by_key(|r| std::cmp::Reverse(r.0));
        }
        let trackers: Vec<_> = rows
            .into_iter()
            .skip(offset)
            .take(LIMIT)
            .map(|(_, row)| row)
            .collect();
        json!({
            "trackers": trackers, "review": review, "counts": counts, "group": choice.review,
            "offset": offset, "limit": LIMIT, "problem": self.policies.problem,
            "uploaded": format::size(all.iter().map(|t| t.uploaded).sum()),
            "seeding": all.iter().filter(|t| t.in_status(Status::Seeding)).count(), "total": all.len(),
        })
    }
}

impl Provider {
    pub(crate) fn save_rule(&mut self, message: &Value) {
        let file = vpn::file().with_file_name("riptide-rules.json");
        match self.policies.save(&file, &self.data, &message["save_rule"]) {
            Ok(()) => {
                self.library.clear();
                self.acknowledge(message);
                self.notify("success", "Seeding rule saved".into(), String::new());
            },
            Err(error) => self.notify("error", "Could not save seeding rule".into(), error),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use {
        crate::{
            Provider, gate,
            model::Torrent,
            policies::{Policies, Rule},
        },
        serde_json::json,
        std::{env, fs},
    };

    #[test]
    fn large_tracker_views_publish_only_the_requested_page() {
        let mut provider = Provider::default();
        let fields = json!({"name":"Private download","private":true,"state":"stoppedUP","tracker":"https://tracker.site.example/passkey"});
        let torrents: serde_json::Map<String, serde_json::Value> = (0..2003)
            .map(|n| (format!("{n:040x}"), fields.clone()))
            .collect();
        provider
            .data
            .apply(&json!({"full_update":true,"torrents":torrents}));
        provider.receive_json(&json!({"page":"trackers","review":{"group":"risk","offset":100}}));
        let value = provider.published();
        let dashboard = &value["trackers"];
        assert_eq!(dashboard["counts"]["risk"], 2003);
        assert_eq!(dashboard["review"][0]["id"], format!("{:040x}", 100));
        assert_eq!(dashboard["review"].as_array().unwrap().len(), 100);
        crate::tests::draw_riptide("trackers", &value, &[]);
        provider.receive_json(&json!({"review":{"group":"inactive","offset":2000.0}}));
        assert_eq!(
            provider.published()["trackers"]["review"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn thresholds_and_freeleech_are_inclusive() {
        let mut t = Torrent {
            ratio: 2.0,
            seeding_time: 3599,
            ..Torrent::default()
        };
        let mut rule = Rule {
            ratio: 2.0,
            hours: 1,
            both: false,
            freeleech: true,
        };
        assert!(!rule.unmet(&t));
        rule.both = true;
        assert!(rule.unmet(&t));
        assert_eq!(rule.remaining(&t), 1);
        t.seeding_time = 3600;
        assert!(!rule.unmet(&t));
        t.ratio = 0.0;
        assert!(rule.unmet(&t));
        t.tags.push("FreeLeech".into());
        assert!(!rule.unmet(&t));
        t.ratio = 3.0;
        t.seeding_time = 0;
        rule.both = false;
        assert!(rule.unmet(&t), "freeleech still needs time");
        rule.freeleech = false;
        rule.hours = 0;
        assert!(!rule.unmet(&t));
        t.ratio = 1.95;
        assert!(rule.unmet(&t));
        rule.ratio = 0.0;
        rule.hours = 1;
        assert!(rule.unmet(&t));
        for value in [
            json!({"ratio":0,"hours":0}),
            json!({"ratio":1,"hours":-1}),
            json!({"ratio":-1,"hours":4}),
            json!({"ratio":1,"hours":1.25}),
            json!({"ratio":1,"hours":0,"freeleech":true}),
        ] {
            assert!(Rule::parse(&value).is_err());
        }
    }

    #[test]
    fn rules_round_trip_and_apply_to_all_announce_hosts_even_after_a_row_is_cached() {
        let file = env::temp_dir().join(format!("riptide-rules-{}.json", std::process::id()));
        let mut p = Provider::default();
        p.data.apply(&json!({"full_update":true,"torrents":{"ab":{"name":"A","private":true,
            "ratio":1.0,"seeding_time":7200,"progress":1.0,"state":"stoppedUP","tracker":"https://a.example/passkey"}},
            "trackers":{"https://a.example/passkey":["ab"],"https://b.example/passkey":["ab"],"https://b.example:99/passkey":["ab"]}}));
        assert_eq!(p.published()["rows"][0]["hit_and_run"], false);
        let rule = json!({"host":"b.example","ratio":1.5,"hours":4.0,"both":true});
        let background = p.policies.clone();
        let old = background.index(&p.data, true);
        let seed = Torrent::from_qbittorrent("ab", &p.data.torrents["ab"]);
        assert!(old.eligible(&seed));
        fs::write(&file, "{}").unwrap();
        assert!(
            p.policies
                .save(&file.join("missing"), &p.data, &rule)
                .is_err()
        );
        assert!(old.is_current(&background));
        p.policies.save(&file, &p.data, &rule).unwrap();
        assert!(!old.is_current(&background));
        assert!(!background.index(&p.data, true).eligible(&seed));
        assert!(!fs::read_to_string(&file).unwrap().contains("passkey"));
        p.policies = Policies::load(&file).unwrap();
        assert!(!gate::open(&json!({"save_rule":rule})));
        assert_eq!(p.published()["rows"][0]["hit_and_run"], true);
        assert!(
            p.policies
                .save(
                    &file,
                    &p.data,
                    &json!({"host":"https://b.example/passkey","reset":true})
                )
                .is_err()
        );
        p.receive_json(&json!({"page":"trackers","select":"ab","check":"ab"}));
        let dashboard = p.published();
        assert_eq!(dashboard["selected"]["hit_and_run"], true);
        assert_eq!(
            dashboard["trackers"]["trackers"].as_array().unwrap().len(),
            2
        );
        p.receive_json(&json!({"review":{"group":"risk"}}));
        let review = &p.published()["trackers"]["review"][0];
        assert_eq!(review["target"], "b.example · 1.5× and 4h");
        assert_eq!(review["left"], "2h 0m");
        assert_eq!(dashboard["trackers"]["counts"]["inactive"], 1);
        assert_eq!(dashboard["trackers"]["counts"]["eligible"], 0);
        p.policies
            .save(&file, &p.data, &json!({"host":"b.example","reset":true}))
            .unwrap();
        assert!(Policies::load(&file).unwrap().snapshot().rules.is_empty());
        fs::remove_file(&file).unwrap();
        assert_eq!(p.published()["trackers"]["counts"]["eligible"], 1);
        p.data
            .apply(&json!({"torrents":{"ab":{"has_tracker_error":true}}}));
        assert_eq!(p.published()["trackers"]["counts"]["eligible"], 0);
        p.receive_json(&json!({"query":"not a match","check":"ab"}));
        assert!(p.receive_json(&json!({"focus":"ab"})));
        assert_eq!(p.choice.page, "torrents");
        assert!(p.choice.query.is_empty() && p.checked.is_empty());
        assert_eq!(p.published()["selected"]["id"], "ab");
    }
}
