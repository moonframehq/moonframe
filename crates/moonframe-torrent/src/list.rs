//! How the torrent list is laid out, kept per server: the grouping and its
//! folded groups, the columns shown and their order, and the second sort.
//! Also the list's own messages: a group's checkbox, inverting the
//! selection, a row or filter's open menu, torrents dropped on a category
//! or tag, and starting or stopping everything in a filter.
//!
//! Messages any mod may send: `group = "status" | "category" | "tracker" |
//! "folder" | "added" | ""`; `fold = "group:<key>"`; `columns = { keys }`;
//! `sort = key` with `shift = true` (the second sort; again, the other way);
//! `check = "group:<key>"` (every row of the group, or none);
//! `check_invert = true`; `check_filter = { kind, id, ticket }` (show the
//! filter and check all it lists; `list.ticket` tells it is done); `menu = id | false` (the row or filter whose
//! menu is open: a torrent's hash, or `filter:<kind>:<id>`).
//!
//! A writer's: `drop_on = { kind = "category" | "tag", id }` with the
//! carried `{ hash }` (sets the category or adds the tag, to every checked
//! torrent when the dragged one is checked); `start`, `stop`,
//! `reannounce` or `recheck` `= { filter = { kind, id } }` (everything in
//! that filter, the search aside).

use {
    crate::{Provider, gate, group, model::Torrent, profiles, storage, view},
    serde_json::{Value, json},
    std::{collections::BTreeSet, path::PathBuf},
};

/// The columns a row can show, `name` always first.
pub(crate) const COLUMNS: &[&str] = &[
    "name",
    "size",
    "progress",
    "status",
    "tracker",
    "seeds",
    "peers",
    "down",
    "up",
    "ratio",
    "eta",
    "added",
    "completed",
    "seeded",
    "category",
    "tags",
    "save_path",
    "queue",
    "availability",
    "ratio_limit",
    "uploaded",
    "downloaded",
];

/// The columns shown until the user chooses: the first eleven.
const DEFAULT_COLUMNS: usize = 11;

/// The most folded groups kept, across all groupings.
const MAX_FOLDED: usize = 256;

#[derive(Default)]
pub(crate) struct List {
    file: Option<PathBuf>,
    pub group: String,
    /// Folded groups, `<grouping>:<key>`, so each grouping keeps its own.
    collapsed: BTreeSet<String>,
    columns: Vec<String>,
    /// The second sort, and whether it runs the other way.
    pub then: Option<(String, bool)>,
    /// The row or filter whose menu is open.
    pub menu: Option<String>,
    /// The last `check_filter`'s ticket, until an action: Remove all's
    /// dialog waits for it, so it never asks about an older selection.
    ticket: Option<i64>,
}

impl List {
    /// The layout saved in `file`, or the default.
    pub(crate) fn open(file: PathBuf) -> Self {
        let saved = profiles::load(&file, Value::Null).unwrap_or(Value::Null);
        let text = |key: &str| saved[key].as_str().unwrap_or("").to_owned();
        let words = |key: &str| -> Vec<String> {
            saved[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        };
        let mut list = Self {
            file: Some(file),
            group: Some(text("group"))
                .filter(|by| group::known(by))
                .unwrap_or_default(),
            collapsed: words("collapsed").into_iter().take(MAX_FOLDED).collect(),
            columns: Vec::new(),
            then: Some(text("then_sort"))
                .filter(|key| COLUMNS.contains(&key.as_str()))
                .map(|key| (key, saved["then_descending"] == true)),
            menu: None,
            ticket: None,
        };
        list.set_columns(&words("columns"));
        list
    }

    fn save(&self) {
        let Some(file) = &self.file else {
            return;
        };
        let value = json!({
            "group": self.group,
            "collapsed": self.collapsed,
            "columns": self.columns,
            "then_sort": self.then.as_ref().map(|(key, _)| key),
            "then_descending": self.then.as_ref().is_some_and(|(_, d)| *d),
        });
        if let Err(problem) = profiles::save(file, &value) {
            tracing::warn!("torrent list layout: {problem}");
        }
    }

    /// Known columns once each, the name first; none chosen is the default.
    fn set_columns(&mut self, keys: &[String]) {
        let mut seen = BTreeSet::new();
        let chosen: Vec<String> = std::iter::once("name")
            .chain(keys.iter().map(String::as_str))
            .filter(|key| COLUMNS.contains(key) && seen.insert(*key))
            .map(str::to_owned)
            .collect();
        self.columns = if chosen.len() > 1 {
            chosen
        } else {
            Vec::new()
        };
    }

    pub(crate) fn columns(&self) -> Vec<&str> {
        if self.columns.is_empty() {
            COLUMNS[..DEFAULT_COLUMNS].to_vec()
        } else {
            self.columns.iter().map(String::as_str).collect()
        }
    }

    pub(crate) fn collapsed(&self, key: &str) -> bool {
        self.collapsed.contains(&format!("{}:{key}", self.group))
    }

    /// `{ group, groups = { { id, label } }, columns, all_columns,
    /// then_sort, then_descending, menu }`.
    pub(crate) fn json(&self) -> Value {
        json!({
            "group": self.group,
            "groups": group::KINDS.iter().map(|(id, label)| json!({"id": id, "label": label})).collect::<Vec<_>>(),
            "columns": self.columns(),
            "all_columns": COLUMNS,
            "then_sort": self.then.as_ref().map(|(key, _)| key),
            "then_descending": self.then.as_ref().is_some_and(|(_, d)| *d),
            "menu": self.menu,
            "ticket": self.ticket,
        })
    }
}

/// Text columns read best from A; numbers biggest first.
pub(crate) fn ascending(key: &str) -> bool {
    matches!(
        key,
        "name" | "status" | "tracker" | "eta" | "category" | "tags" | "save_path" | "queue"
    )
}

impl Provider {
    /// Take the list's messages. `Some(publish)` when it was one, `None`
    /// to go on (a drop or a filter's action rewritten into an ordinary
    /// action, or another message).
    pub(crate) fn receive_list(&mut self, message: &mut Value) -> Option<bool> {
        // A drag passing over a filter: nothing to do or show.
        if let Some(target) = message.get("drop_on") {
            return self.dropped(target.clone(), message);
        }
        if !gate::open(message) {
            // An action from a menu closes it.
            self.list.menu = None;
            self.list.ticket = None;
            self.expand_filter(message);
            return None;
        }
        let mut handled = false;
        let mut save = false;
        // The ticket answers only the `check_filter` that set it: any later
        // message (another check, a search) may change what is checked.
        self.list.ticket = None;
        if let Some(menu) = message.get("menu") {
            self.list.menu = menu.as_str().filter(|id| !id.is_empty()).map(str::to_owned);
            // `{ check_all = true, menu = false }` goes on to check them.
            handled = message.as_object().is_some_and(|keys| keys.len() == 1);
        }
        if let Some(by) = message.get("group").and_then(Value::as_str) {
            if by.is_empty() || group::known(by) {
                self.list.group = by.to_owned();
                save = true;
            }
            handled = true;
        }
        if let Some(key) = message
            .get("fold")
            .and_then(Value::as_str)
            .and_then(|id| id.strip_prefix(group::PREFIX))
        {
            // Only a group the list shows folds, and only so many: any mod
            // may send this, and the set is saved.
            let folded = format!("{}:{key}", self.list.group);
            if self.list.collapsed.remove(&folded) {
                save = true;
            } else if self.list.collapsed.len() < MAX_FOLDED
                && !self.list.group.is_empty()
                && !self.group_members(key).is_empty()
            {
                self.list.collapsed.insert(folded);
                save = true;
            }
            handled = true;
        }
        if let Some(keys) = message.get("columns").and_then(Value::as_array) {
            let keys: Vec<String> = keys
                .iter()
                .filter_map(|k| k.as_str().map(str::to_owned))
                .collect();
            self.list.set_columns(&keys);
            save = true;
            handled = true;
        }
        if let Some(key) = message.get("sort").and_then(Value::as_str) {
            let then = self.list.then.as_ref().map(|(k, d)| (k.as_str(), *d));
            if message.get("shift") == Some(&Value::Bool(true)) {
                if key != self.choice.sort && COLUMNS.contains(&key) {
                    self.list.then = Some(match then {
                        Some((own, descending)) if own == key => (key.to_owned(), !descending),
                        _ => (key.to_owned(), !ascending(key)),
                    });
                    save = true;
                }
                handled = true;
            } else if then.is_some_and(|(own, _)| own == key) {
                // The second sort becomes the first: it goes.
                self.list.then = None;
                save = true;
            }
        }
        if let Some(key) = message
            .get("check")
            .and_then(Value::as_str)
            .and_then(|id| id.strip_prefix(group::PREFIX))
        {
            let members = self.group_members(key);
            if members.iter().all(|hash| self.checked.contains(hash)) {
                for hash in &members {
                    self.checked.remove(hash);
                }
            } else {
                self.checked.extend(members);
            }
            handled = true;
        }
        if message.get("check_invert") == Some(&Value::Bool(true)) {
            let visible = self.visible_hashes(false);
            self.checked = visible.difference(&self.checked).cloned().collect();
            handled = true;
        }
        if let Some(filter) = message.get("check_filter") {
            self.choice.filter_kind = filter["kind"].as_str().unwrap_or("status").to_owned();
            self.choice.filter_id = filter["id"].as_str().unwrap_or("").to_owned();
            self.choice.query.clear();
            self.checked = self.visible_hashes(false);
            self.list.ticket = filter["ticket"].as_i64();
            handled = true;
        }
        if save {
            self.list.save();
        }
        handled.then_some(true)
    }

    /// Torrents dropped on a category or a tag in the filters.
    fn dropped(&mut self, target: Value, message: &mut Value) -> Option<bool> {
        if message["phase"] != "drop" || message["from"] != "torrents" {
            return Some(false);
        }
        let hash = message["carry"]["hash"].as_str().unwrap_or("");
        if !self.data.torrents.contains_key(hash) {
            return Some(false);
        }
        let hashes: Vec<String> = if self.checked.contains(hash) && self.checked.len() > 1 {
            self.visible_hashes(true).into_iter().collect()
        } else {
            vec![hash.to_owned()]
        };
        let id = target["id"].as_str().unwrap_or("");
        *message = match target["kind"].as_str() {
            Some("category") => json!({ "set_category": { "hashes": hashes, "category": id } }),
            Some("tag") if !id.is_empty() => json!({ "tags": { "hashes": hashes, "add": [id] } }),
            _ => return Some(false),
        };
        None
    }

    /// `start = { filter = { kind, id } }` and the like: every torrent in
    /// the filter, whatever the search.
    fn expand_filter(&self, message: &mut Value) {
        for key in ["start", "stop", "reannounce", "recheck"] {
            let Some(filter) = message.get(key).and_then(|v| v.get("filter")) else {
                continue;
            };
            let group = view::Group::new(
                filter["kind"].as_str().unwrap_or("status"),
                filter["id"].as_str().unwrap_or(""),
            );
            let mut built = self.built.borrow_mut();
            built.update(&self.data);
            let hashes: Vec<&str> = built
                .torrents()
                .iter()
                .filter(|t| group.holds(&self.data, t))
                .map(|t| t.hash.as_str())
                .collect();
            message[key] = json!(hashes);
        }
    }

    /// The listed torrents in the group `key` of the current grouping.
    fn group_members(&self, key: &str) -> Vec<String> {
        let mut built = self.built.borrow_mut();
        built.update(&self.data);
        let filter = view::Filter::new(&self.data, &self.choice);
        built
            .torrents()
            .iter()
            .filter(|t| filter.shows(t) && group::key(t, &self.list.group) == key)
            .map(|t| t.hash.clone())
            .collect()
    }

    /// What the open row menu copies: `{ id, name, hash_v1, hash_v2,
    /// magnet, comment, content_path, local }`, or null.
    pub(crate) fn menu_json(&self, all: &[Torrent]) -> Value {
        let Some(id) = &self.list.menu else {
            return Value::Null;
        };
        let Some(t) = all.iter().find(|t| &t.hash == id) else {
            return Value::Null;
        };
        let local = self
            .client
            .as_ref()
            .is_some_and(|client| storage::local(client.url()));
        json!({
            "id": t.hash,
            "name": t.name,
            "hash_v1": t.hash_v1,
            "hash_v2": t.hash_v2,
            "magnet": magnet(t),
            "comment": t.comment,
            "content_path": t.content_path,
            "local": local,
        })
    }
}

/// A magnet link with the hashes and the name, never the trackers: their
/// announce addresses hold the user's passkey.
fn magnet(t: &Torrent) -> String {
    let mut link = String::from("magnet:?");
    if !t.hash_v1.is_empty() {
        link.push_str(&format!("xt=urn:btih:{}&", t.hash_v1));
    }
    if !t.hash_v2.is_empty() {
        link.push_str(&format!("xt=urn:btmh:1220{}&", t.hash_v2));
    }
    link.push_str("dn=");
    for byte in t.name.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            link.push(char::from(byte));
        } else {
            link.push_str(&format!("%{byte:02X}"));
        }
    }
    link
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "list_bench.rs"]
mod bench;
