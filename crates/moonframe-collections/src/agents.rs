//! Agent-facing socket and namespace grant registry for `moonframe-collections`.

use {
    crate::{
        mcp::SERVER,
        model::{Patch, Put, Query, validate_namespace},
        provider::{NAME, OPENS, Watchers},
        store::Store,
    },
    moonframe_providers::mcp::{
        pass::{pass, write_private},
        socket::{self, Listening},
    },
    serde::Deserialize,
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, BTreeSet},
        path::Path,
        sync::{Arc, Mutex, PoisonError, Weak},
    },
};

static LISTENS: Mutex<Weak<Answering>> = Mutex::new(Weak::new());

/// Explicit namespace grants from mods/managers to chat windows (`window -> {namespaces}`).
#[derive(Default)]
pub(crate) struct Grants(Mutex<BTreeMap<String, BTreeSet<String>>>);

impl Grants {
    pub(crate) fn grant(&self, window: &str, namespace: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(window.to_owned())
            .or_default()
            .insert(namespace.to_owned());
    }

    pub(crate) fn revoke(&self, window: &str) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(window);
    }

    pub(crate) fn allowed(&self, window: &str, namespace: &str) -> bool {
        if window == namespace {
            return true;
        }
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(window)
            .is_some_and(|set| set.contains(namespace))
    }
}

pub(crate) struct Answering {
    listening: Listening,
    secret: String,
}

fn is_window(window: &str) -> bool {
    window
        .strip_prefix("window-")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

/// Returns the MCP server configuration for `window`'s agent when the
/// `collections` provider is running.
pub fn servers(exe: &Path, window: &str) -> Vec<Value> {
    if !is_window(window) {
        return Vec::new();
    }
    moonframe_providers::started(NAME, OPENS);
    let Some(listens) = LISTENS.lock().ok().and_then(|l| l.upgrade()) else {
        return Vec::new();
    };
    let path = listens.listening.path();
    let file = path.with_extension(format!("{}.pass", pass("file", window)));
    if let Err(error) = write_private(&file, &pass(&listens.secret, window)) {
        tracing::warn!("collections: cannot write pass for {window}: {error}");
        return Vec::new();
    }
    vec![json!({
        "name": SERVER,
        "command": exe,
        "args": ["mcp", "collections", "--socket", path, "--window", window, "--pass-file", file],
        "env": [],
    })]
}

#[derive(Deserialize)]
struct Asked {
    window: String,
    pass: String,
    tool: String,
    #[serde(default)]
    args: Value,
}

pub(crate) fn listen(
    path: &Path,
    secret: &str,
    store: Arc<Store>,
    grants: Arc<Grants>,
    watchers: Arc<Watchers>,
) -> Result<Arc<Answering>, String> {
    let checks = secret.to_owned();
    let listening = socket::serve(path, "collections", move |line| {
        let answer = serde_json::from_str::<Asked>(line)
            .map_err(|e| e.to_string())
            .and_then(|asked| {
                if !is_window(&asked.window) {
                    return Err("invalid window".into());
                }
                if asked.pass != pass(&checks, &asked.window) {
                    return Err(
                        "this chat's collection tools are from another run; start a new chat"
                            .into(),
                    );
                }
                run(
                    &store,
                    &grants,
                    &watchers,
                    &asked.window,
                    &asked.tool,
                    &asked.args,
                )
            });
        match answer {
            Ok(text) => json!({ "text": text }),
            Err(error) => json!({ "error": error }),
        }
        .to_string()
    })?;
    let answering = Arc::new(Answering {
        listening,
        secret: secret.to_owned(),
    });
    if let Ok(mut listens) = LISTENS.lock() {
        *listens = Arc::downgrade(&answering);
    }
    Ok(answering)
}

pub(crate) fn run(
    store: &Store,
    grants: &Grants,
    watchers: &Watchers,
    window: &str,
    tool: &str,
    args: &Value,
) -> Result<String, String> {
    let namespace = args
        .get("namespace")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(window);
    validate_namespace(namespace)?;
    if !grants.allowed(window, namespace) {
        return Err(format!(
            "this chat does not have access to collection namespace `{namespace}`"
        ));
    }
    match tool {
        "collection_list" => {
            let query = Query {
                kind: args.get("kind").and_then(Value::as_str).map(str::to_owned),
                kinds: Vec::new(),
                parent: args
                    .get("parent")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                status: args
                    .get("status")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                query: args.get("query").and_then(Value::as_str).map(str::to_owned),
                limit: args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok()),
            };
            let (records, revision) = store.list(namespace, &query)?;
            let (items, truncated) = crate::model::summarize(records);
            Ok(json!({
                "namespace": namespace,
                "revision": revision,
                "items": items,
                "truncated": truncated,
            })
            .to_string())
        },
        "collection_get" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or("missing `id`")?;
            let record = store
                .get(namespace, id)?
                .ok_or_else(|| format!("record `{id}` not found in `{namespace}`"))?;
            serde_json::to_string(&record).map_err(|e| e.to_string())
        },
        "collection_put" => {
            let mut value = args.clone();
            if let Some(obj) = value.as_object_mut() {
                obj.remove("namespace");
            }
            let put: Put =
                serde_json::from_value(value).map_err(|e| format!("invalid put: {e}"))?;
            let (record, revision) = store.put(namespace, put)?;
            watchers.notify(store, namespace);
            Ok(json!({ "record": record, "revision": revision }).to_string())
        },
        "collection_patch" => {
            let mut value = args.clone();
            if let Some(obj) = value.as_object_mut() {
                obj.remove("namespace");
            }
            let patch: Patch =
                serde_json::from_value(value).map_err(|e| format!("invalid patch: {e}"))?;
            let (record, revision) = store.patch(namespace, patch)?;
            watchers.notify(store, namespace);
            Ok(json!({ "record": record, "revision": revision }).to_string())
        },
        "collection_delete" => {
            let id = args
                .get("id")
                .and_then(Value::as_str)
                .ok_or("missing `id`")?;
            let (deleted, revision) = store.delete(namespace, id)?;
            if deleted {
                watchers.notify(store, namespace);
            }
            Ok(json!({ "deleted": deleted, "revision": revision }).to_string())
        },
        other => Err(format!("unknown collection tool `{other}`")),
    }
}
