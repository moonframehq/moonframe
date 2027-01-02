//! Native `collections` provider: dispatches SQLite operations off the main
//! thread, enforces per-mod namespace isolation, pushes live updates to
//! watching views, and hosts the scoped MCP socket for agents.

use {
    crate::{
        agents::{self, Answering, Grants},
        model::{Patch, Put, Query, summarize, validate_namespace},
        store::Store,
    },
    moonframe_core::Data,
    moonframe_packages::paths,
    moonframe_providers::{
        Handle, Mods, Native, from_json, mcp::socket, native::Origin, owner, to_json,
    },
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, HashMap},
        hash::{DefaultHasher, Hash as _, Hasher as _},
        path::{Path, PathBuf},
        sync::{Arc, Mutex, PoisonError, mpsc},
        thread,
        time::Duration,
    },
};

pub(crate) const NAME: &str = "collections";
pub(crate) const OPENS: Duration = Duration::from_secs(5);

/// The SQLite file where collections live for this app profile.
pub fn file() -> PathBuf {
    paths::state_dir().join("collections.sqlite")
}

pub fn native() -> Box<dyn Native> {
    let db = file();
    let profile = moonframe_providers::profile().unwrap_or(paths::name());
    let key = paths::state_dir().join(format!("collections-{profile}.key"));
    Box::new(Collections::new(db, key))
}

#[derive(Clone, Debug)]
struct Watch {
    namespace: String,
    query: Query,
}

pub(crate) struct Watchers {
    host: Handle,
    entries: Mutex<BTreeMap<(Origin, String), Watch>>,
}

impl Watchers {
    pub(crate) fn new(host: Handle) -> Self {
        Self {
            host,
            entries: Mutex::new(BTreeMap::new()),
        }
    }

    fn set(&self, origin: Origin, from: &str, watch: Watch) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((origin, from.to_owned()), watch);
    }

    fn remove(&self, origin: Origin, from: &str) {
        self.entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&(origin, from.to_owned()));
    }

    fn build_payload(store: &Store, watch: &Watch) -> Option<Data> {
        let payload = match store.list(&watch.namespace, &watch.query) {
            Ok(page) => {
                let (items, data_truncated) = summarize(page.records);
                json!({
                    "collections": {
                        "namespace": watch.namespace,
                        "revision": page.revision,
                        "items": items,
                        "truncated": page.has_more || data_truncated,
                    }
                })
            },
            Err(error) => json!({ "collections": { "error": error } }),
        };
        match from_json(&payload) {
            Ok(data) => Some(data),
            Err(error) => {
                tracing::warn!("collections: watch payload conversion failed: {error}");
                from_json(&json!({ "collections": { "error": format!("watch payload too large: {error}") } })).ok()
            },
        }
    }

    fn push_one(&self, store: &Store, origin: Origin, from: &str, watch: &Watch) {
        if let Some(msg) = Self::build_payload(store, watch) {
            self.host.send_to_origin(origin, from, msg);
        }
    }

    pub(crate) fn notify(&self, store: &Store, namespace: &str) {
        let matched: Vec<(Origin, String, Watch)> = self
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|(_, w)| w.namespace == namespace)
            .map(|((origin, from), w)| (*origin, from.clone(), w.clone()))
            .collect();
        let mut cache: HashMap<Query, Option<Data>> = HashMap::new();
        for (origin, from, watch) in matched {
            let msg = cache
                .entry(watch.query.clone())
                .or_insert_with(|| Self::build_payload(store, &watch));
            if let Some(msg) = msg {
                self.host.send_to_origin(origin, &from, msg.clone());
            }
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Heard {
    namespace: Option<String>,
    watch: Option<Value>,
    unwatch: bool,
    get: Option<String>,
    list: Option<Value>,
    put: Option<Put>,
    patch: Option<Patch>,
    delete: Option<String>,
    grant: Option<GrantMsg>,
    revoke: Option<String>,
    reply: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GrantMsg {
    chat: String,
    #[serde(default)]
    namespace: Option<String>,
}

struct Task {
    origin: Origin,
    from: String,
    message: Value,
}

pub(crate) struct Collections {
    db: PathBuf,
    key: PathBuf,
    managers: Mods,
    store: Option<Arc<Store>>,
    grants: Arc<Grants>,
    watchers: Option<Arc<Watchers>>,
    worker: Option<(mpsc::Sender<Task>, thread::JoinHandle<()>)>,
    answering: Option<Arc<Answering>>,
}

impl Collections {
    pub(crate) fn new(db: PathBuf, key: PathBuf) -> Self {
        Self {
            db,
            key,
            managers: Mods::default(),
            store: None,
            grants: Arc::new(Grants::default()),
            watchers: None,
            worker: None,
            answering: None,
        }
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    pub(crate) fn in_memory_for_test(key: PathBuf) -> Self {
        Self {
            db: PathBuf::new(),
            key,
            managers: Mods::default(),
            store: Some(Arc::new(Store::in_memory().unwrap())),
            grants: Arc::new(Grants::default()),
            watchers: None,
            worker: None,
            answering: None,
        }
    }
}

impl Drop for Collections {
    fn drop(&mut self) {
        if let Some((tx, handle)) = self.worker.take() {
            drop(tx);
            let _ = handle.join();
        }
    }
}

/// Resolves the bare mod name of `from`, rejecting confined `:` entries.
fn mod_namespace(from: &str) -> Result<String, String> {
    if from.contains(':') {
        return Err("confined mods cannot access persistent collections".into());
    }
    let root = owner(from);
    let bare = root.split('#').next().unwrap_or(root);
    validate_namespace(bare)?;
    Ok(bare.to_owned())
}

fn target_namespace(
    from: &str,
    requested: Option<&str>,
    managers: &Mods,
) -> Result<String, String> {
    let own = mod_namespace(from)?;
    let Some(req) = requested.filter(|s| !s.is_empty()) else {
        return Ok(own);
    };
    validate_namespace(req)?;
    if req == own || managers.allows(from) {
        return Ok(req.to_owned());
    }
    Err(format!("namespace `{req}` belongs to another mod"))
}

fn handle_task(
    host: &Handle,
    store: &Store,
    grants: &Grants,
    watchers: &Watchers,
    managers: &Mods,
    task: Task,
) {
    let heard: Heard = match serde_json::from_value(task.message) {
        Ok(heard) => heard,
        Err(error) => {
            send_reply(
                host,
                task.origin,
                &task.from,
                json!({ "collections": { "error": format!("invalid message: {error}") } }),
            );
            return;
        },
    };
    let reply_tag = heard.reply.clone();
    let wrap = |mut body: Value| {
        if let (Some(tag), Some(obj)) = (&reply_tag, body.as_object_mut()) {
            obj.insert("reply".into(), tag.clone());
        }
        json!({ "collections": body })
    };
    if heard.unwatch {
        watchers.remove(task.origin, &task.from);
        return;
    }
    if let Some(window) = heard.revoke {
        if managers.allows(&task.from) && heard.namespace.is_none() {
            grants.revoke(&window);
        } else if let Ok(ns) = target_namespace(&task.from, heard.namespace.as_deref(), managers) {
            grants.revoke_namespace(&window, &ns);
        }
        return;
    }
    if let Some(grant) = heard.grant {
        if !agents::is_window(&grant.chat) {
            send_reply(
                host,
                task.origin,
                &task.from,
                wrap(json!({ "error": format!("invalid chat window `{}`", grant.chat) })),
            );
            return;
        }
        match target_namespace(&task.from, grant.namespace.as_deref(), managers) {
            Ok(ns) => {
                grants.grant(&grant.chat, &ns);
                send_reply(
                    host,
                    task.origin,
                    &task.from,
                    wrap(json!({ "ok": true, "granted": ns, "chat": grant.chat })),
                );
            },
            Err(error) => send_reply(
                host,
                task.origin,
                &task.from,
                wrap(json!({ "error": error })),
            ),
        }
        return;
    }
    let ns = match target_namespace(&task.from, heard.namespace.as_deref(), managers) {
        Ok(ns) => ns,
        Err(error) => {
            send_reply(
                host,
                task.origin,
                &task.from,
                wrap(json!({ "error": error })),
            );
            return;
        },
    };
    if let Some(watch_val) = heard.watch {
        if watch_val == json!(false) {
            watchers.remove(task.origin, &task.from);
            return;
        }
        let query: Query = if watch_val == json!(true) || watch_val.is_null() {
            Query::default()
        } else {
            match serde_json::from_value(watch_val) {
                Ok(q) => q,
                Err(error) => {
                    send_reply(
                        host,
                        task.origin,
                        &task.from,
                        wrap(json!({ "error": format!("invalid watch filter: {error}") })),
                    );
                    return;
                },
            }
        };
        let watch = Watch {
            namespace: ns,
            query,
        };
        watchers.set(task.origin, &task.from, watch.clone());
        watchers.push_one(store, task.origin, &task.from, &watch);
        return;
    }
    if let Some(id) = heard.get {
        let body = match store.get(&ns, &id) {
            Ok(record) => json!({ "ok": true, "namespace": ns, "record": record }),
            Err(error) => json!({ "error": error }),
        };
        send_reply(host, task.origin, &task.from, wrap(body));
        return;
    }
    if let Some(list_val) = heard.list {
        let query: Query = if list_val == json!(true) || list_val.is_null() {
            Query::default()
        } else {
            match serde_json::from_value(list_val) {
                Ok(q) => q,
                Err(error) => {
                    send_reply(
                        host,
                        task.origin,
                        &task.from,
                        wrap(json!({ "error": format!("invalid list filter: {error}") })),
                    );
                    return;
                },
            }
        };
        let body = match store.list(&ns, &query) {
            Ok(page) => {
                let (items, data_truncated) = summarize(page.records);
                json!({
                    "ok": true,
                    "namespace": ns,
                    "revision": page.revision,
                    "items": items,
                    "truncated": page.has_more || data_truncated,
                })
            },
            Err(error) => json!({ "error": error }),
        };
        send_reply(host, task.origin, &task.from, wrap(body));
        return;
    }
    if let Some(put) = heard.put {
        let body = match store.put(&ns, put) {
            Ok((record, revision)) => {
                watchers.notify(store, &ns);
                json!({ "ok": true, "namespace": ns, "record": record, "revision": revision })
            },
            Err(error) => json!({ "error": error }),
        };
        send_reply(host, task.origin, &task.from, wrap(body));
        return;
    }
    if let Some(patch) = heard.patch {
        let body = match store.patch(&ns, patch) {
            Ok((record, revision)) => {
                watchers.notify(store, &ns);
                json!({ "ok": true, "namespace": ns, "record": record, "revision": revision })
            },
            Err(error) => json!({ "error": error }),
        };
        send_reply(host, task.origin, &task.from, wrap(body));
        return;
    }
    if let Some(id) = heard.delete {
        let body = match store.delete(&ns, &id) {
            Ok((deleted, revision)) => {
                if deleted {
                    watchers.notify(store, &ns);
                }
                json!({ "ok": true, "namespace": ns, "deleted": deleted, "revision": revision })
            },
            Err(error) => json!({ "error": error }),
        };
        send_reply(host, task.origin, &task.from, wrap(body));
    }
}

fn send_reply(host: &Handle, origin: Origin, to: &str, payload: Value) {
    match from_json(&payload) {
        Ok(msg) => host.send_to_origin(origin, to, msg),
        Err(error) => {
            tracing::warn!("collections: reply conversion failed for {to}: {error}");
            if let Ok(fallback) = from_json(
                &json!({ "collections": { "error": format!("reply too large: {error}") } }),
            ) {
                host.send_to_origin(origin, to, fallback);
            }
        },
    }
}

/// Deterministic per provider folder and profile key (matching `boards`,
/// `accounts`, `msgvault`, `calendars`, and `memories`): chats and their MCP
/// tool args outlive app restarts, so the address stays stable across launches.
fn socket_address(dir: &Path, key: &Path) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    (dir, key).hash(&mut hasher);
    socket::address(&format!("collections-{:016x}.sock", hasher.finish()))
}

impl Native for Collections {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.managers = Mods::from_settings(host.settings(), "managers");
        let store = match &self.store {
            Some(store) => Arc::clone(store),
            None => match Store::open(&self.db) {
                Ok(store) => Arc::new(store),
                Err(error) => {
                    host.publish_json(&json!({ "available": false, "error": error.to_string() }));
                    return Ok(());
                },
            },
        };
        self.store = Some(Arc::clone(&store));
        let watchers = Arc::new(Watchers::new(host.clone()));
        self.watchers = Some(Arc::clone(&watchers));

        let (tx, rx) = mpsc::channel::<Task>();
        let worker_host = host.clone();
        let worker_store = Arc::clone(&store);
        let worker_grants = Arc::clone(&self.grants);
        let worker_watchers = Arc::clone(&watchers);
        let worker_managers = self.managers.clone();
        let handle = thread::Builder::new()
            .name("collections-worker".into())
            .spawn(move || {
                while let Ok(task) = rx.recv() {
                    handle_task(
                        &worker_host,
                        &worker_store,
                        &worker_grants,
                        &worker_watchers,
                        &worker_managers,
                        task,
                    );
                }
            })
            .map_err(|e| format!("cannot start collections worker: {e}"))?;
        self.worker = Some((tx, handle));

        let tools = moonframe_providers::mcp::pass::secret(&self.key).and_then(|secret| {
            let sock = socket_address(host.dir(), &self.key);
            agents::listen(
                &sock,
                &secret,
                Arc::clone(&store),
                Arc::clone(&self.grants),
                Arc::clone(&watchers),
            )
        });
        match tools {
            Ok(answering) => self.answering = Some(answering),
            Err(error) => tracing::warn!("collections: no agent MCP tools: {error}"),
        }

        host.publish_json(&json!({ "available": true }));
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let Some((tx, _)) = &self.worker else {
            send_reply(
                host,
                host.origin(),
                from,
                json!({ "collections": { "error": "collections provider is unavailable" } }),
            );
            return;
        };
        let _ = tx.send(Task {
            origin: host.origin(),
            from: from.to_owned(),
            message: to_json(&message),
        });
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::*,
        moonframe_providers::{Event, from_json},
    };

    #[test]
    fn namespace_isolation_live_watchers_and_agent_grants() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, rx) = mpsc::channel();
        let host = Handle::new(
            "collections",
            dir.path(),
            from_json(&json!({ "managers": ["shell"] })).unwrap(),
            Arc::new(move |event| {
                let _ = tx.send(event);
            }),
        );
        let mut provider = Collections::in_memory_for_test(dir.path().join("c.key"));
        provider.start(&host).unwrap();

        let mut inbox: Vec<(String, Value)> = Vec::new();
        let mut next_sent = |to_want: &str| -> Value {
            if let Some(pos) = inbox.iter().position(|(to, _)| to == to_want) {
                return inbox.remove(pos).1;
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(5);
            while std::time::Instant::now() < deadline {
                if let Ok(Event::Sent { to, msg, .. }) = rx.recv_timeout(Duration::from_millis(50))
                {
                    let val = to_json(&msg);
                    if to == to_want {
                        return val;
                    }
                    inbox.push((to, val));
                }
            }
            panic!("timed out waiting for message to {to_want}; buffered: {inbox:?}");
        };

        // Two views of `studio` watch the same namespace.
        provider.receive(
            &host,
            "studio#shown",
            from_json(&json!({ "watch": true })).unwrap(),
        );
        let initial = next_sent("studio#shown");
        assert_eq!(initial["collections"]["namespace"], json!("studio"));
        assert_eq!(initial["collections"]["items"], json!([]));

        provider.receive(
            &host,
            "studio#navigation",
            from_json(&json!({ "watch": true })).unwrap(),
        );
        let _ = next_sent("studio#navigation");

        // Writing from `studio#topbar` notifies both `studio#shown` and `studio#navigation`.
        provider.receive(
            &host,
            "studio#topbar",
            from_json(&json!({
                "put": { "kind": "film", "id": "jd", "title": "JD · Film", "data": { "cut": "05" } }
            }))
            .unwrap(),
        );
        let reply = next_sent("studio#topbar");
        assert_eq!(reply["collections"]["ok"], json!(true));
        let shown_push = next_sent("studio#shown");
        assert_eq!(shown_push["collections"]["items"][0]["id"], json!("jd"));
        let nav_push = next_sent("studio#navigation");
        assert_eq!(nav_push["collections"]["items"][0]["id"], json!("jd"));

        // Another plugin cannot read or write `studio`'s namespace.
        provider.receive(
            &host,
            "evil#shown",
            from_json(&json!({ "namespace": "studio", "get": "jd" })).unwrap(),
        );
        let denied = next_sent("evil#shown");
        assert!(
            denied["collections"]["error"]
                .as_str()
                .unwrap()
                .contains("another mod"),
            "{denied}"
        );

        // Confined mods (`received:`, `scratch:`) are always rejected.
        provider.receive(
            &host,
            "received:c1#shown",
            from_json(&json!({ "watch": true })).unwrap(),
        );
        let confined = next_sent("received:c1#shown");
        assert!(
            confined["collections"]["error"]
                .as_str()
                .unwrap()
                .contains("confined"),
            "{confined}"
        );

        // Granting `window-21` lets that agent write to `studio` and push live to watchers!
        provider.receive(
            &host,
            "studio#shown",
            from_json(&json!({ "grant": { "chat": "window-21" } })).unwrap(),
        );
        let granted = next_sent("studio#shown");
        assert_eq!(granted["collections"]["granted"], json!("studio"));
        assert_eq!(granted["collections"]["chat"], json!("window-21"));

        let store = Arc::clone(provider.store.as_ref().unwrap());
        let watchers = Arc::clone(provider.watchers.as_ref().unwrap());
        let grants = Arc::clone(&provider.grants);
        // Ungranted chat `window-99` is refused.
        assert!(
            agents::run(
                &store,
                &grants,
                &watchers,
                "window-99",
                "collection_list",
                &json!({ "namespace": "studio" }),
            )
            .is_err()
        );
        // Granted chat `window-21` writes a beat and triggers a live watch update!
        agents::run(
            &store,
            &grants,
            &watchers,
            "window-21",
            "collection_put",
            &json!({ "namespace": "studio", "kind": "beat", "id": "b02", "parent": "jd", "title": "The embrace" }),
        )
        .unwrap();
        let live = next_sent("studio#shown");
        assert_eq!(live["collections"]["items"].as_array().unwrap().len(), 2);

        // Owning mod `studio` can revoke its own namespace from `window-21`.
        provider.receive(
            &host,
            "studio#shown",
            from_json(&json!({ "revoke": "window-21" })).unwrap(),
        );
        // Sync with worker via a harmless get so the revoke has processed.
        provider.receive(
            &host,
            "studio#shown",
            from_json(&json!({ "get": "jd" })).unwrap(),
        );
        let _ = next_sent("studio#shown");
        assert!(
            agents::run(
                &store,
                &grants,
                &watchers,
                "window-21",
                "collection_list",
                &json!({ "namespace": "studio" }),
            )
            .is_err()
        );

        // Security: a plugin mod named `window-2` is completely isolated from
        // chat `window-2`'s ungranted agent calls (and forged `chat:*` namespaces).
        provider.receive(
            &host,
            "window-2#shown",
            from_json(&json!({
                "put": { "kind": "secret", "id": "s1", "title": "Plugin secret" }
            }))
            .unwrap(),
        );
        let _ = next_sent("window-2#shown");
        assert!(
            agents::run(
                &store,
                &grants,
                &watchers,
                "window-2",
                "collection_get",
                &json!({ "namespace": "window-2", "id": "s1" }),
            )
            .is_err()
        );
        assert!(
            agents::run(
                &store,
                &grants,
                &watchers,
                "window-2",
                "collection_list",
                &json!({ "namespace": "chat:window-1" }),
            )
            .is_err()
        );
        // Omitting `namespace` writes to `chat:window-2` without touching mod `window-2`.
        agents::run(
            &store,
            &grants,
            &watchers,
            "window-2",
            "collection_put",
            &json!({ "kind": "note", "id": "s1", "title": "Chat scratch" }),
        )
        .unwrap();
        assert_eq!(
            store.get("window-2", "s1").unwrap().unwrap().title,
            "Plugin secret"
        );
        assert_eq!(
            store.get("chat:window-2", "s1").unwrap().unwrap().title,
            "Chat scratch"
        );

        // Value-count budget: 10 records with 1,100-number arrays stay within
        // `from_json`'s 10,000-value cap by omitting trailing `data` instead of
        // dropping the watch push.
        let wide: Vec<usize> = (0..1_100).collect();
        for i in 0..10 {
            store
                .put("wide", Put {
                    kind: "item".into(),
                    id: Some(format!("w-{i}")),
                    parent: None,
                    title: format!("Wide {i}"),
                    status: None,
                    tags: vec![],
                    data: json!({ "samples": wide }),
                })
                .unwrap();
        }
        provider.receive(
            &host,
            "wide#shown",
            from_json(&json!({ "watch": true })).unwrap(),
        );
        let wide_push = next_sent("wide#shown");
        assert_eq!(
            wide_push["collections"]["items"].as_array().unwrap().len(),
            10
        );
        assert_eq!(wide_push["collections"]["truncated"], json!(true));
        assert!(
            wide_push["collections"]["items"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["data_omitted"] == json!(true))
        );

        // Partial list (limit smaller than matching count) sets `truncated = true`.
        provider.receive(
            &host,
            "wide#shown",
            from_json(&json!({ "list": { "limit": 3 } })).unwrap(),
        );
        let partial = next_sent("wide#shown");
        assert_eq!(partial["collections"]["items"].as_array().unwrap().len(), 3);
        assert_eq!(partial["collections"]["truncated"], json!(true));
    }
}
