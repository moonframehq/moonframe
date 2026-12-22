//! One cursor for the provider's sync stream. Standalone Web API reads
//! never advance it. A stale or missing rid always gets a complete answer.
use {
    crate::native::{Native, free_space, global_ratio, options::Shown, state, store::Store},
    moonframe_libtorrent::Status,
    serde_json::{Map, Value, json},
    std::{
        collections::{BTreeMap, BTreeSet, HashMap},
        path::Path,
    },
};

#[derive(Default)]
pub(crate) struct Cursor {
    rid: u64,
    entries: HashMap<String, Previous>,
    trackers: BTreeMap<String, BTreeSet<String>>,
    trackers_at: Option<std::time::Instant>,
    categories: Map<String, Value>,
    tags: BTreeSet<String>,
    server: Map<String, Value>,
}

struct Previous {
    status: Status,
    error: bool,
    unreachable: bool,
    category: String,
    tags: Vec<String>,
    shown: Shown,
    seen: u64,
}

impl Cursor {
    pub(super) fn torrent(
        &mut self,
        status: Status,
        store: &Store,
        error: bool,
        unreachable: bool,
        shown: Shown,
    ) -> Option<Value> {
        if let Some(prev) = self.entries.get_mut(&status.hash) {
            prev.seen = self.rid;
            // Elapsed seed time is often the only change on a quiet seed.
            let elapsed = prev.status.seeding_seconds != status.seeding_seconds;
            prev.status.seeding_seconds = status.seeding_seconds;
            if prev.status == status
                && prev.error == error
                && prev.unreachable == unreachable
                && prev.category == store.category(&status.hash)
                && prev.tags == store.torrent_tags(&status.hash)
                && prev.shown == shown
            {
                return elapsed.then(|| json!({"seeding_time":status.seeding_seconds}));
            }
            let mut current = fields_for(
                &status,
                error,
                unreachable,
                store.category(&status.hash),
                store.torrent_tags(&status.hash),
            );
            let old = fields_for(
                &prev.status,
                prev.error,
                prev.unreachable,
                &prev.category,
                &prev.tags,
            );
            if let Some(map) = current.as_object_mut() {
                map.retain(|k, v| (elapsed && k == "seeding_time") || old.get(k) != Some(v));
                // The options' fields, only when they may have changed.
                if prev.shown != shown
                    || prev.status.options != status.options
                    || prev.status.paused != status.paused
                {
                    let old = super::share::fields(&prev.status, &prev.shown);
                    map.extend(
                        super::share::fields(&status, &shown)
                            .into_iter()
                            .filter(|(k, v)| old.get(k) != Some(v)),
                    );
                }
            }
            prev.status = status;
            prev.error = error;
            prev.unreachable = unreachable;
            prev.shown = shown;
            prev.category = store.category(&prev.status.hash).to_owned();
            prev.tags = store.torrent_tags(&prev.status.hash).to_vec();
            return (!current.as_object().is_some_and(Map::is_empty)).then_some(current);
        }
        let row = fields(store, &status, error, unreachable, &shown);
        self.entries.insert(status.hash.clone(), Previous {
            shown,
            category: store.category(&status.hash).to_owned(),
            tags: store.torrent_tags(&status.hash).to_vec(),
            status,
            error,
            unreachable,
            seen: self.rid,
        });
        Some(row)
    }
}

impl Native {
    pub(crate) fn maindata(&mut self, since: Option<u64>) -> Value {
        self.housekeeping();
        let statuses = self.engine.statuses();
        self.read_trackers(&statuses);
        let mut standalone = Cursor::default();
        let cursor = if since.is_some() {
            &mut self.cursor
        } else {
            &mut standalone
        };
        let full = cursor.rid == 0 || since != Some(cursor.rid);
        let rid = cursor.rid.wrapping_add(1).max(1);
        if full {
            *cursor = Cursor::default();
        }
        cursor.rid = rid;
        let mut torrents = Map::new();
        let (mut down, mut up, mut peers) = (0i64, 0i64, 0i64);
        let ratio = global_ratio(&statuses);
        let now = crate::now();
        self.share_due.clear();
        for mut status in statuses {
            let (error, unreachable) = self
                .trackers
                .get(&status.hash)
                .map_or((false, false), |(_, failed, offline)| (*failed, *offline));
            down += i64::from(status.download_rate);
            up += i64::from(status.upload_rate);
            peers += i64::from(status.num_peers);
            let hash = status.hash.clone();
            let moving = status.download_rate > 0 || status.upload_rate > 0;
            let shown = self.options.shown(&hash, moving, now);
            if !shown.torrent.name.is_empty() {
                status.name.clone_from(&shown.torrent.name);
            }
            if let Some(action) = super::share::due(&status, &shown, now) {
                self.share_due.push((hash.clone(), action));
            }
            if let Some(fields) = cursor.torrent(status, &self.store, error, unreachable, shown) {
                torrents.insert(hash, fields);
            }
        }
        let mut removed = Vec::new();
        cursor.entries.retain(|hash, prev| {
            if prev.seen == rid {
                true
            } else {
                removed.push(hash.clone());
                false
            }
        });
        // Tracker membership changes only when we read tracker lists or
        // remove a torrent. Do not rebuild the inverse map on every tick.
        let mut changed_trackers = Map::new();
        let mut lost_trackers = Vec::new();
        if full || cursor.trackers_at != self.trackers_at || !removed.is_empty() {
            let mut trackers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
            for (hash, (urls, ..)) in &self.trackers {
                if cursor.entries.contains_key(hash) {
                    for url in urls {
                        trackers
                            .entry(url.clone())
                            .or_default()
                            .insert(hash.clone());
                    }
                }
            }
            lost_trackers = cursor
                .trackers
                .keys()
                .filter(|k| !trackers.contains_key(*k))
                .cloned()
                .collect();
            changed_trackers = trackers
                .iter()
                .filter(|(k, v)| cursor.trackers.get(*k) != Some(*v))
                .map(|(k, v)| (k.clone(), json!(v)))
                .collect();
            cursor.trackers = trackers;
            cursor.trackers_at = self.trackers_at;
        }
        let categories: Map<String, Value> = self
            .store
            .categories
            .keys()
            .map(|name| {
                (
                    name.clone(),
                    json!({"name":name,"savePath":self.store.folder(name)}),
                )
            })
            .collect();
        let listening = self.engine.listen_error().is_empty();
        let mut server = json!({
            "dl_info_speed":down,"up_info_speed":up,
            "free_space_on_disk":free_space(Path::new(&self.store.save_path)),
            "dht_nodes":self.engine.dht_nodes(),
            "engine_problem":self.problems.last().map(|s|crate::format::mask_addresses(s)),
            "connection_status":if listening {"connected"}else{"disconnected"},
            "use_alt_speed_limits":self.store.alt_speeds,
            "total_peer_connections":peers,
            "global_ratio":ratio,
            "last_external_address_v4":self.engine.external_address(),
        });
        if let Some(fields) = server.as_object_mut() {
            fields.retain(|k, v| cursor.server.get(k) != Some(v));
            cursor.server.extend(fields.clone());
        }
        let mut answer = json!({
            "rid":rid,"full_update":full,"torrents_removed":removed,
            "trackers_removed":lost_trackers,
            "categories_removed":cursor.categories.keys().filter(|k|!categories.contains_key(*k)).collect::<Vec<_>>(),
            "tags":self.store.tags.difference(&cursor.tags).collect::<Vec<_>>(),
            "tags_removed":cursor.tags.difference(&self.store.tags).collect::<Vec<_>>(),
        });
        answer["server_state"] = server;
        answer["torrents"] = Value::Object(torrents);
        answer["categories"] = Value::Object(
            categories
                .iter()
                .filter(|(k, v)| cursor.categories.get(*k) != Some(*v))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect(),
        );
        answer["trackers"] = Value::Object(changed_trackers);
        cursor.categories = categories;
        cursor.tags.clone_from(&self.store.tags);
        answer
    }
}

/// A whole row: its status and its options.
fn fields(store: &Store, s: &Status, error: bool, unreachable: bool, shown: &Shown) -> Value {
    let mut row = fields_for(
        s,
        error,
        unreachable,
        store.category(&s.hash),
        store.torrent_tags(&s.hash),
    );
    if let Some(map) = row.as_object_mut() {
        map.extend(super::share::fields(s, shown));
    }
    row
}

fn fields_for(
    s: &Status,
    error: bool,
    unreachable: bool,
    category: &str,
    tags: &[String],
) -> Value {
    let ratio = super::share::ratio(s);
    let left = (s.total_wanted - s.total_done).max(0);
    let eta = if s.download_rate > 0 {
        left / i64::from(s.download_rate)
    } else {
        8_640_000
    };
    json!({
        "name": s.name,
        "size": s.total_wanted,
        "total_size": s.total_size,
        "progress": s.progress,
        "state": state(s),
        "dlspeed": s.download_rate,
        "upspeed": s.upload_rate,
        "ratio": ratio,
        "eta": eta,
        "num_seeds": s.num_seeds,
        "num_complete": s.num_complete,
        "num_leechs": (s.num_peers - s.num_seeds).max(0),
        "num_incomplete": s.num_incomplete,
        "category": category,
        "tags": tags.join(", "),
        "tracker": s.current_tracker,
        "private": s.is_private,
        "has_metadata": s.has_metadata,
        "has_tracker_error": error,
        "has_tracker_warning": false,
        "has_other_announce_error": unreachable,
        "added_on": s.added_time,
        "completion_on": if s.completed_time > 0 { s.completed_time } else { -1 },
        "seeding_time": s.seeding_seconds,
        "uploaded": s.all_time_upload,
        "downloaded": s.all_time_download,
        "save_path": s.save_path,
    })
}
