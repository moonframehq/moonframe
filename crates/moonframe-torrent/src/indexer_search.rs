//! Torznab search (Prowlarr, Jackett): the indexers the user adds, one tab
//! a search, and their results in one table with filters by name, seeds
//! and size. **Add** fetches the result's .torrent (or takes its magnet)
//! and hands it to the asking mod, which opens the Add dialog with it, so
//! cross-seed matching and the VPN guard apply as to any other add.
//!
//! Indexer keys and result links (which carry keys and passkeys) stay in
//! the provider: the page shows names, counts and masked addresses only.
//! qBittorrent's Python search plugins are left out on purpose.
//!
//! Messages: `indexer_key = true, value` and `indexer_url = true, value`
//! (the key and address typed, sent here alone, as either may hold a
//! key); `search_indexer = { name }` adds one with them;
//! `search_remove_indexer = id`; `search_toggle_indexer = id`;
//! `search_text = true, value` (the words typed); `search = "words"` (or
//! `true`: those typed, or the `value` sent with it) opens a tab; `search_add = id` (a result of the open tab);
//! `search_clear_history = true`; and, from any mod, `search_view = { tab?,
//! close?, sort?, name?, min_seeds?, min_size?, max_size? }` (sizes in GB).

// keep-sorted start
#[cfg(unix)]
mod bound;
mod fetch;
mod indexers;
mod torznab;
// keep-sorted end

use {
    crate::{Provider, format, now, vpn, words::words},
    fetch::Answer,
    indexers::Saved,
    moonframe_core::{Data, ListSource, SharedList},
    moonframe_providers::Handle,
    serde_json::{Value, json},
    std::{cell::RefCell, cmp::Ordering, path::PathBuf, sync::mpsc},
    torznab::Found,
};

/// Tabs kept open; the oldest closes past it.
const TABS: usize = 8;
/// Results kept in one tab.
const RESULTS: usize = 2000;

#[derive(Default)]
pub(crate) struct Search {
    saved: Option<Saved>,
    /// The key typed for the next indexer added.
    key: String,
    /// The address typed for it: a pasted one may hold its key.
    url: String,
    /// The words typed in the search field.
    typed: String,
    tabs: Vec<Tab>,
    open: u64,
    next_tab: u64,
    /// Adds whose .torrent is on its way, and the mod to hand it to.
    adding: Vec<(String, String, mpsc::Receiver<Result<Answer, String>>)>,
    next_file: u64,
    /// The rows last published, and their list.
    published: RefCell<Option<(Vec<Data>, SharedList)>>,
}

struct Tab {
    id: u64,
    query: String,
    found: Vec<Found>,
    /// Indexers not answered yet.
    waiting: Vec<(String, bool, mpsc::Receiver<Result<Answer, String>>)>,
    errors: Vec<String>,
    view: View,
}

words! {
    /// What a tab's results can be sorted by.
    #[derive(Default)]
    Order {
        Name = "name",
        Source = "source",
        Size = "size",
        /// Until the user chooses: the most seeds first.
        #[default]
        Seeds = "seeds",
        Peers = "peers",
        Date = "date",
        Category = "category",
    }
}

impl Order {
    /// Whether its first sort goes up: text from A, numbers biggest first.
    const fn ascending(self) -> bool {
        matches!(self, Self::Name | Self::Source | Self::Category)
    }

    fn compare(self, a: &Found, b: &Found) -> Ordering {
        match self {
            Self::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            Self::Source => a.source.cmp(&b.source),
            Self::Size => a.size.cmp(&b.size),
            Self::Seeds => a.seeds.cmp(&b.seeds),
            Self::Peers => a.peers.cmp(&b.peers),
            Self::Date => a.date.cmp(&b.date),
            Self::Category => a.category.cmp(b.category),
        }
    }
}

#[derive(Clone, Default, PartialEq)]
struct View {
    sort: Order,
    descending: bool,
    name: String,
    min_seeds: i64,
    /// Bytes; 0 for no bound.
    min_size: i64,
    max_size: i64,
}

impl Search {
    fn saved(&mut self) -> &mut Saved {
        self.saved.get_or_insert_with(|| Saved::load(Saved::file()))
    }

    fn tab(&self) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id == self.open)
    }

    /// Open a tab for `query` and ask every enabled indexer.
    fn start(&mut self, query: &str, exit: &fetch::Exit) -> Result<(), String> {
        let query = query.trim();
        if query.is_empty() {
            return Err("Type what to search for".to_owned());
        }
        let saved = self.saved();
        let waiting: Vec<_> = saved
            .indexers
            .iter()
            .filter(|i| i.enabled)
            .map(|i| {
                let url = torznab::search_url(&i.url, &i.key, query);
                let local = fetch::host_nearby(&i.url);
                (
                    i.name.clone(),
                    local,
                    fetch::spawn(url, exit.clone(), local),
                )
            })
            .collect();
        if waiting.is_empty() {
            return Err("Add an indexer first, or turn one on".to_owned());
        }
        saved.remember(query);
        let _ = saved.save();
        self.next_tab += 1;
        self.tabs.push(Tab {
            id: self.next_tab,
            query: query.to_owned(),
            found: Vec::new(),
            waiting,
            errors: Vec::new(),
            view: View {
                sort: Order::Seeds,
                descending: true,
                ..View::default()
            },
        });
        let excess = self.tabs.len().saturating_sub(TABS);
        self.tabs.drain(..excess);
        self.open = self.next_tab;
        Ok(())
    }

    /// Take what indexers answered. Returns whether anything came.
    fn collect(&mut self) -> bool {
        let mut came = false;
        for tab in &mut self.tabs {
            let mut index = 0;
            while index < tab.waiting.len() {
                let answer = match tab.waiting[index].2.try_recv() {
                    Ok(answer) => answer,
                    Err(mpsc::TryRecvError::Empty) => {
                        index += 1;
                        continue;
                    },
                    Err(mpsc::TryRecvError::Disconnected) => Err("no answer".to_owned()),
                };
                let (name, local, _) = tab.waiting.remove(index);
                came = true;
                let read = match answer {
                    Ok(Answer::Body(bytes)) => {
                        torznab::parse(&String::from_utf8_lossy(&bytes), &name)
                    },
                    Ok(Answer::Magnet(_)) => Err("not a search answer".to_owned()),
                    Err(problem) => Err(problem),
                };
                match read {
                    Ok(found) => {
                        let room = RESULTS.saturating_sub(tab.found.len());
                        tab.found
                            .extend(found.into_iter().take(room).map(|f| Found { local, ..f }));
                    },
                    Err(problem) => tab.errors.push(format!("{name}: {problem}")),
                }
            }
        }
        came
    }

    /// A message for the view, from any mod.
    fn view(&mut self, change: &Value) {
        if let Some(id) = change["tab"].as_u64()
            && self.tabs.iter().any(|t| t.id == id)
        {
            self.open = id;
        }
        if let Some(id) = change["close"].as_u64() {
            self.tabs.retain(|t| t.id != id);
            if self.open == id {
                self.open = self.tabs.last().map_or(0, |t| t.id);
            }
        }
        let open = self.open;
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == open) else {
            return;
        };
        let view = &mut tab.view;
        if let Some(order) = change["sort"].as_str().and_then(Order::parse) {
            if view.sort == order {
                view.descending = !view.descending;
            } else {
                view.sort = order;
                view.descending = !order.ascending();
            }
        }
        if let Some(name) = change["name"].as_str() {
            view.name = name.to_owned();
        }
        let number = |key: &str| {
            let value = &change[key];
            value
                .as_f64()
                .or_else(|| value.as_str().and_then(|t| t.trim().parse().ok()))
                .or_else(|| value.as_str().map(|_| 0.0))
        };
        #[allow(clippy::cast_possible_truncation)]
        let bytes = |gb: f64| (gb.max(0.0) * 1e9) as i64;
        if let Some(seeds) = number("min_seeds") {
            #[allow(clippy::cast_possible_truncation)]
            let seeds = seeds.max(0.0) as i64;
            view.min_seeds = seeds;
        }
        if let Some(gb) = number("min_size") {
            view.min_size = bytes(gb);
        }
        if let Some(gb) = number("max_size") {
            view.max_size = bytes(gb);
        }
    }

    /// The open tab's results that pass its filters, in its order, by
    /// their index in the tab.
    fn shown(tab: &Tab) -> Vec<usize> {
        let view = &tab.view;
        let words: Vec<String> = view
            .name
            .split_whitespace()
            .map(str::to_lowercase)
            .collect();
        let mut shown: Vec<usize> = tab
            .found
            .iter()
            .enumerate()
            .filter(|(_, f)| {
                f.seeds >= view.min_seeds
                    && f.size >= view.min_size
                    && (view.max_size == 0 || f.size <= view.max_size)
                    && (words.is_empty() || {
                        let name = f.name.to_lowercase();
                        words.iter().all(|w| name.contains(w.as_str()))
                    })
            })
            .map(|(index, _)| index)
            .collect();
        let found = &tab.found;
        shown.sort_by(|a, b| {
            let (a, b) = (&found[*a], &found[*b]);
            let order = view.sort.compare(a, b);
            if view.descending {
                order.reverse()
            } else {
                order
            }
        });
        shown
    }

    /// What the Search page shows, and its rows as a list.
    pub(crate) fn page(&self) -> Data {
        let saved = self.saved.as_ref();
        let tab = self.tab();
        let shown = tab.map(Self::shown).unwrap_or_default();
        let now = now();
        let rows: Vec<Data> = tab
            .map(|tab| {
                shown
                    .iter()
                    .map(|&index| {
                        let f = &tab.found[index];
                        Data::map([
                            ("id", Data::from(i64::try_from(index).unwrap_or(0))),
                            ("name", f.name.as_str().into()),
                            ("source", f.source.as_str().into()),
                            ("size", format::size(f.size).into()),
                            ("seeds", f.seeds.into()),
                            ("peers", f.peers.into()),
                            ("date", format::ago(f.date, now).into()),
                            ("category", f.category.into()),
                            ("magnet", f.link.starts_with("magnet:").into()),
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default();
        let list = {
            let mut published = self.published.borrow_mut();
            match &*published {
                Some((old, list)) if *old == rows => list.clone(),
                _ => {
                    let list = SharedList::new(std::sync::Arc::new(Rows(rows.clone())));
                    *published = Some((rows, list.clone()));
                    list
                },
            }
        };
        let tabs: Vec<Value> = self
            .tabs
            .iter()
            .map(|t| json!({ "id": t.id, "query": t.query, "count": t.found.len(), "busy": !t.waiting.is_empty() }))
            .collect();
        let open = tab.map(|t| {
            let v = &t.view;
            #[allow(clippy::cast_precision_loss)]
            let gb = |bytes: i64| bytes as f64 / 1e9;
            json!({
                "id": t.id,
                "query": t.query,
                "found": t.found.len(),
                "shown": shown.len(),
                "waiting": t.waiting.iter().map(|(name, ..)| name).collect::<Vec<_>>(),
                "errors": t.errors,
                "sort": v.sort.word(),
                "descending": v.descending,
                "name": v.name,
                "min_seeds": v.min_seeds,
                "min_size": gb(v.min_size),
                "max_size": gb(v.max_size),
            })
        });
        let meta = json!({
            "indexers": saved.map_or(Value::Array(Vec::new()), Saved::json),
            "history": saved.map(|s| s.history.clone()).unwrap_or_default(),
            "key_typed": !self.key.is_empty(),
            "url_typed": !self.url.is_empty(),
            "tabs": tabs,
            "open": open,
            "fetching": !self.adding.is_empty(),
        });
        let mut page = moonframe_providers::from_json(&meta).unwrap_or(Data::Nil);
        if let Data::Map(map) = &mut page {
            map.insert("rows".into(), Data::VirtualList(list));
        }
        page
    }
}

/// Published rows, read one at a time by the view.
#[derive(Debug)]
pub(crate) struct Rows(pub(crate) Vec<Data>);

impl ListSource for Rows {
    fn len(&self) -> usize {
        self.0.len()
    }

    // Each snapshot is a new list, never changed in place.
    fn revision(&self) -> u64 {
        0
    }

    fn get(&self, index: usize) -> Option<Data> {
        self.0.get(index).cloned()
    }
}

impl Provider {
    /// The search messages. Returns whether it was one.
    pub(crate) fn receive_search(&mut self, message: &Value, from: &str) -> bool {
        let search = &mut self.search;
        let result = if message.get("indexer_key").is_some() {
            search.key = message["value"].as_str().unwrap_or("").trim().to_owned();
            Ok(None)
        } else if message.get("indexer_url").is_some() {
            search.url = message["value"].as_str().unwrap_or("").trim().to_owned();
            Ok(None)
        } else if let Some(add) = message.get("search_indexer") {
            let key = std::mem::take(&mut search.key);
            let url = std::mem::take(&mut search.url);
            let name = add["name"].as_str().unwrap_or("").to_owned();
            let saved = search.saved();
            let result = saved.add(&name, &url, key.clone()).and_then(|()| {
                saved.save().inspect_err(|_| {
                    saved.indexers.pop();
                })
            });
            if result.is_err() {
                // Kept, to fix the address and try again.
                search.key = key;
                search.url = url;
            }
            result.map(|()| Some("Indexer added"))
        } else if let Some(id) = message["search_remove_indexer"].as_u64() {
            let saved = search.saved();
            saved.indexers.retain(|i| i.id != id);
            saved.save().map(|()| None)
        } else if let Some(id) = message["search_toggle_indexer"].as_u64() {
            let saved = search.saved();
            for indexer in saved.indexers.iter_mut().filter(|i| i.id == id) {
                indexer.enabled = !indexer.enabled;
            }
            saved.save().map(|()| None)
        } else if message.get("search_clear_history").is_some() {
            let saved = search.saved();
            saved.history.clear();
            saved.save().map(|()| None)
        } else if message.get("search_text").is_some() {
            search.typed = message["value"].as_str().unwrap_or("").to_owned();
            Ok(None)
        } else if let Some(query) = message.get("search") {
            let exit = self.guard.as_ref().and_then(vpn::Guard::exit);
            let query = query
                .as_str()
                .or_else(|| message["value"].as_str())
                .unwrap_or(&search.typed)
                .to_owned();
            self.search.start(&query, &exit).map(|()| None)
        } else if let Some(id) = message["search_add"].as_u64() {
            self.fetch_result(id, from).map(|()| None)
        } else if let Some(change) = message.get("search_view") {
            self.search.view(change);
            Ok(None)
        } else {
            return false;
        };
        match result {
            Ok(Some(done)) => {
                self.acknowledge(message);
                self.notify("success", done.to_owned(), String::new());
            },
            Ok(None) => {},
            Err(problem) => self.notify("error", "Search: that didn't work".to_owned(), problem),
        }
        true
    }

    /// Fetch result `id` of the open tab for the Add dialog of `from`.
    fn fetch_result(&mut self, id: u64, from: &str) -> Result<(), String> {
        let search = &mut self.search;
        let found = search
            .tab()
            .and_then(|tab| tab.found.get(usize::try_from(id).ok()?))
            .ok_or_else(|| "That result is gone: search again".to_owned())?
            .clone();
        let owner = moonframe_providers::owner(from).to_owned();
        if found.link.to_ascii_lowercase().starts_with("magnet:") {
            let (tx, rx) = mpsc::channel();
            let _ = tx.send(Ok(Answer::Magnet(found.link)));
            search.adding.push((owner, found.name, rx));
            return Ok(());
        }
        let exit = self.guard.as_ref().and_then(vpn::Guard::exit);
        search.adding.push((
            owner,
            found.name,
            fetch::spawn(found.link, exit, found.local),
        ));
        Ok(())
    }

    /// Take indexers' answers and fetched .torrent files; hand the latter
    /// to the mod that asked, never publishing them.
    pub(crate) fn search_tick(&mut self, host: &Handle) {
        if self.choice.page == "search" {
            self.search.saved();
        }
        self.search.collect();
        let mut index = 0;
        while index < self.search.adding.len() {
            let answer = match self.search.adding[index].2.try_recv() {
                Ok(answer) => answer,
                Err(mpsc::TryRecvError::Empty) => {
                    index += 1;
                    continue;
                },
                Err(mpsc::TryRecvError::Disconnected) => Err("no answer".to_owned()),
            };
            let (owner, name, _) = self.search.adding.remove(index);
            let ready = match answer {
                Ok(Answer::Magnet(link)) => Ok(json!({ "links": link })),
                Ok(Answer::Body(bytes)) => self
                    .search
                    .keep_file(&name, &bytes)
                    .map(|path| json!({ "files": [path.display().to_string()] })),
                Err(problem) => Err(problem),
            };
            match ready
                .map(|ready| moonframe_providers::from_json(&json!({ "search_ready": ready })))
            {
                Ok(Ok(answer)) => host.send(&owner, answer),
                Ok(Err(problem)) => tracing::warn!("search: {problem}"),
                Err(problem) => self.notify("error", format!("Could not fetch {name}"), problem),
            }
        }
    }
}

impl Search {
    /// Write a fetched .torrent where the Add dialog can read it, under the
    /// result's name.
    fn keep_file(&mut self, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
        if bytes.first() != Some(&b'd') {
            return Err("the indexer did not send a .torrent".to_owned());
        }
        let folder = vpn::file().with_file_name("riptide-search");
        if self.next_file == 0 {
            // Last session's downloads were added or dropped by now.
            let _ = std::fs::remove_dir_all(&folder);
        }
        self.next_file += 1;
        let folder = folder.join(self.next_file.to_string());
        std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
        let safe: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || " .-_()[]".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .take(120)
            .collect();
        let safe = safe.trim().trim_start_matches('.');
        let path = folder.join(format!(
            "{}.torrent",
            if safe.is_empty() {
                "result"
            } else {
                safe
            }
        ));
        std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests;
