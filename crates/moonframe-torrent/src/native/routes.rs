//! The Web API paths the native engine answers, in one table each for GET
//! and POST. A feature adds its line here, pointing at a handler in its own
//! module.

use {
    super::{Native, category_name_ok, interfaces, option_routes as options},
    crate::qbit::Failure,
    moonframe_libtorrent::{Engine, Move, Toggle},
    serde_json::{Map, Value, json},
};

/// A GET handler: the engine and the decoded query.
pub(super) type Get = fn(&mut Native, &Query) -> Result<Value, Failure>;
/// A POST handler: the engine and the form, its `hashes` already resolved.
pub(super) type Post = fn(&mut Native, &Form) -> Result<String, Failure>;

/// What GET answers, by path.
const GET: &[(&str, Get)] = &[
    // keep-sorted start
    ("app/networkInterfaceAddressList", interface_addresses),
    ("app/networkInterfaceList", interface_list),
    ("app/preferences", |native, _| Ok(native.preferences())),
    ("sync/maindata", |native, query| {
        Ok(native.maindata(Some(query.param("rid").parse().unwrap_or(0))))
    }),
    ("sync/torrentPeers", |native, query| {
        Ok(native.peers_of(&query.param("hash")))
    }),
    ("torrents/categories", categories),
    ("torrents/files", |native, query| {
        Ok(native.files_of(&query.param("hash")))
    }),
    ("torrents/info", info),
    ("torrents/properties", properties),
    ("torrents/trackers", |native, query| {
        Ok(native.trackers_of(&query.param("hash")))
    }),
    ("transfer/info", |native, _| {
        Ok(native.maindata(None)["server_state"].clone())
    }),
    // keep-sorted end
];

/// What POST answers, by path.
const POST: &[(&str, Post)] = &[
    // keep-sorted start
    ("app/setPreferences", super::preferences::set),
    ("auth/login", |_, _| Ok("Ok.".to_owned())),
    ("torrents/addTags", |native, form| tag(native, form, true)),
    ("torrents/bottomPrio", |native, form| {
        options::queue(native, form, Move::Bottom)
    }),
    ("torrents/createCategory", create_category),
    ("torrents/decreasePrio", |native, form| {
        options::queue(native, form, Move::Down)
    }),
    ("torrents/delete", delete),
    ("torrents/filePrio", file_priority),
    ("torrents/increasePrio", |native, form| {
        options::queue(native, form, Move::Up)
    }),
    ("torrents/pause", |native, form| {
        each(native, form, Engine::pause)
    }),
    ("torrents/reannounce", |native, form| {
        each(native, form, Engine::reannounce)
    }),
    ("torrents/recheck", |native, form| {
        each(native, form, Engine::recheck)
    }),
    ("torrents/removeTags", |native, form| {
        tag(native, form, false)
    }),
    ("torrents/rename", options::rename),
    ("torrents/renameFile", |native, form| {
        native.rename(
            &form.field("hash"),
            &form.field("oldPath"),
            &form.field("newPath"),
        )
    }),
    ("torrents/renameFolder", options::rename_folder),
    ("torrents/resume", |native, form| {
        each(native, form, Engine::resume)
    }),
    ("torrents/setCategory", set_category),
    ("torrents/setDownloadLimit", |native, form| {
        options::limit(native, form, false)
    }),
    ("torrents/setForceStart", |native, form| {
        options::switch(native, form, Toggle::ForceStart)
    }),
    ("torrents/setLocation", |native, form| {
        native.relocate(&form.hashes, &form.field("location"))
    }),
    ("torrents/setShareLimits", options::share_limits),
    ("torrents/setSuperSeeding", |native, form| {
        options::switch(native, form, Toggle::SuperSeeding)
    }),
    ("torrents/setUploadLimit", |native, form| {
        options::limit(native, form, true)
    }),
    ("torrents/start", |native, form| {
        each(native, form, Engine::resume)
    }),
    ("torrents/stop", |native, form| {
        each(native, form, Engine::pause)
    }),
    ("torrents/toggleFirstLastPiecePrio", |native, form| {
        options::toggle_first_last(native, form)
    }),
    ("torrents/toggleSequentialDownload", |native, form| {
        options::toggle_sequential(native, form)
    }),
    ("torrents/topPrio", |native, form| {
        options::queue(native, form, Move::Top)
    }),
    ("transfer/toggleSpeedLimitsMode", |native, _| {
        native.store.alt_speeds = !native.store.alt_speeds;
        native.apply();
        Ok(String::new())
    }),
    // keep-sorted end
];

fn find<T: Copy>(table: &[(&str, T)], path: &str) -> Option<T> {
    table
        .iter()
        .find(|(route, _)| *route == path)
        .map(|(_, handler)| *handler)
}

/// A request's query, decoded as API clients encode it: `tv%2Fhd`,
/// `Movies%20%26%20TV`.
pub(super) struct Query(Vec<(String, String)>);

impl Query {
    /// The value given for `key`, if any (`category=` is given and empty).
    pub(super) fn given(&self, key: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, value)| value.clone())
    }

    pub(super) fn param(&self, key: &str) -> String {
        self.given(key).unwrap_or_default()
    }
}

/// A posted form, with its `hashes` (`all`, or joined by `|`) resolved.
pub(super) struct Form<'a> {
    fields: &'a [(&'a str, &'a str)],
    pub(super) hashes: Vec<String>,
}

impl Form<'_> {
    pub(super) fn field(&self, key: &str) -> String {
        self.fields
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| (*v).to_owned())
            .unwrap_or_default()
    }
}

impl Native {
    pub(crate) fn get_text(&mut self, path: &str) -> Result<String, Failure> {
        match path {
            "app/version" => Ok(Self::version()),
            "app/webapiVersion" => Ok("2.11.0".to_owned()),
            _ => self.get_json(path).map(|value| value.to_string()),
        }
    }

    pub(crate) fn get_json(&mut self, path: &str) -> Result<Value, Failure> {
        let (route, query) = path.split_once('?').unwrap_or((path, ""));
        if route.starts_with("rss/") {
            return self.feeds.read(route);
        }
        let handler = find(GET, route).ok_or(Failure::Status(404))?;
        handler(self, &Query(crate::webapi::urlencoded(query)))
    }

    pub(crate) fn post_form(
        &mut self,
        path: &str,
        form: &[(&str, &str)],
    ) -> Result<String, Failure> {
        let mut form = Form {
            fields: form,
            hashes: Vec::new(),
        };
        form.hashes = self.hashes(&form.field("hashes"));
        if path.starts_with("rss/") {
            return self.feeds.act(path, |key| form.field(key));
        }
        let handler = find(POST, path).ok_or(Failure::Status(404))?;
        handler(self, &form)
    }
}

/// `act` on each torrent of the form, failing when any one fails.
fn each(
    native: &mut Native,
    form: &Form,
    act: fn(&mut Engine, &str) -> bool,
) -> Result<String, Failure> {
    let hashes = &form.hashes;
    let failed = hashes
        .iter()
        .filter(|hash| !act(&mut native.engine, hash))
        .count();
    if failed > 0 {
        return Err(crate::storage::invalid(&format!(
            "{failed} of {} operations failed",
            hashes.len()
        )));
    }
    Ok(String::new())
}

/// What Sonarr, Radarr and the like read through the Web API.
fn info(native: &mut Native, query: &Query) -> Result<Value, Failure> {
    let data = native.maindata(None);
    // Absent: every category; empty: the uncategorized, as qBittorrent does.
    let category = query.given("category");
    let wanted: Vec<String> = query
        .param("hashes")
        .split('|')
        .filter(|h| !h.is_empty())
        .map(str::to_owned)
        .collect();
    Ok(data["torrents"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(hash, fields)| {
            (wanted.is_empty() || wanted.contains(hash))
                && category
                    .as_deref()
                    .is_none_or(|wanted| fields["category"] == wanted)
        })
        .map(|(hash, fields)| {
            let mut row = fields.clone();
            row["hash"] = json!(hash);
            row["content_path"] = json!(format!(
                "{}/{}",
                fields["save_path"].as_str().unwrap_or(""),
                fields["name"].as_str().unwrap_or("")
            ));
            row
        })
        .collect())
}

fn categories(native: &mut Native, _: &Query) -> Result<Value, Failure> {
    Ok(native
        .store
        .categories
        .keys()
        .map(|name| {
            (
                name.clone(),
                json!({ "name": name, "savePath": native.store.folder(name) }),
            )
        })
        .collect::<Map<String, Value>>()
        .into())
}

fn properties(native: &mut Native, query: &Query) -> Result<Value, Failure> {
    let hash = query.param("hash");
    let data = native.maindata(None);
    let fields = data
        .pointer(&format!("/torrents/{hash}"))
        .cloned()
        .ok_or(Failure::Status(404))?;
    Ok(json!({
        "save_path": fields["save_path"],
        "total_size": fields["total_size"],
        "seeding_time": fields["seeding_time"],
        "total_uploaded": fields["uploaded"],
        "total_downloaded": fields["downloaded"],
        "share_ratio": fields["ratio"],
        "addition_date": fields["added_on"],
        "completion_date": fields["completion_on"],
        "is_private": fields["private"],
    }))
}

fn interface_list(_: &mut Native, _: &Query) -> Result<Value, Failure> {
    Ok(interfaces()
        .into_iter()
        .map(|(name, _)| json!({ "name": name, "value": name }))
        .collect())
}

fn interface_addresses(_: &mut Native, query: &Query) -> Result<Value, Failure> {
    let wanted = query.param("iface");
    Ok(interfaces()
        .into_iter()
        .filter(|(name, _)| *name == wanted)
        .flat_map(|(_, addresses)| addresses)
        .map(Value::String)
        .collect())
}

fn delete(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let files = form.field("deleteFiles") == "true";
    if files {
        native.exclusive(&form.hashes)?;
    }
    for hash in &form.hashes {
        if !native.engine.remove(hash, files) {
            return Err(crate::storage::invalid("Torrent no longer exists"));
        }
        native.store.torrents.remove(hash);
        native.options.forget(hash);
    }
    native.store.save(&native.file);
    Ok(String::new())
}

fn set_category(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let category = form.field("category");
    if !category.is_empty() && !native.store.categories.contains_key(&category) {
        return Err(Failure::Refused(409, "no such category".to_owned()));
    }
    for hash in &form.hashes {
        native.store.torrents.entry(hash.clone()).or_default().0 = category.clone();
    }
    native.store.save(&native.file);
    Ok(String::new())
}

/// `torrents/addTags` when `add`, `torrents/removeTags` otherwise.
fn tag(native: &mut Native, form: &Form, add: bool) -> Result<String, Failure> {
    let tags: Vec<String> = form
        .field("tags")
        .split(',')
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();
    for hash in &form.hashes {
        let entry = &mut native.store.torrents.entry(hash.clone()).or_default().1;
        for tag in &tags {
            if add {
                if !entry.contains(tag) {
                    entry.push(tag.clone());
                }
            } else {
                entry.retain(|t| t != tag);
            }
        }
    }
    if add {
        native.store.tags.extend(tags);
    }
    native.store.save(&native.file);
    Ok(String::new())
}

fn create_category(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let category = form.field("category");
    if !category_name_ok(&category) {
        return Err(Failure::Refused(400, "not a category name".to_owned()));
    }
    native
        .store
        .categories
        .insert(category, form.field("savePath"));
    native.store.save(&native.file);
    Ok(String::new())
}

fn file_priority(native: &mut Native, form: &Form) -> Result<String, Failure> {
    let hash = form.field("hash");
    // qBittorrent's 0 skip, 1 normal, 6 high, 7 maximum; libtorrent's normal
    // is 4.
    let priority = match form.field("priority").parse::<i32>().unwrap_or(1) {
        1 => 4,
        other => other.clamp(0, 7),
    };
    let mut done = true;
    for id in form
        .field("id")
        .split('|')
        .filter_map(|i| i.parse::<i32>().ok())
    {
        done &= native.engine.set_file_priority(&hash, id, priority);
    }
    // New file priorities reset the pieces': first and last again.
    if native.options.torrent(&hash).first_last {
        native.engine.set_first_last(&hash, true);
    }
    if done {
        Ok(String::new())
    } else {
        Err(Failure::Refused(
            409,
            "its metadata has not come yet".to_owned(),
        ))
    }
}
