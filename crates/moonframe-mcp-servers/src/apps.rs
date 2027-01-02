//! Successful gateway results only. No call path back from an app.
//! The gateway gets a per-process delivery capability in its environment.
//! The gateway clears the environment when spawning upstream commands.

// keep-sorted start
mod adapter;
mod resource;
#[cfg(test)]
mod tests;
// keep-sorted end

pub use adapter::stdio;

use {
    crate::{approval, permissions::Rules},
    herdr_mcp::gateway::{Config, folder_id},
    moonframe_connections::Permission,
    moonframe_providers::{Handle, mcp::socket},
    serde_json::{Value, json},
    std::{
        collections::VecDeque,
        path::{Path, PathBuf},
        sync::{
            Arc, Mutex, Weak,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    },
    uuid::Uuid,
};

const ENV: &str = "MOONFRAME_MCP_APPS";
const MAX_PACKET: usize = 896 * 1024;
const KEPT: usize = 12;

struct Page {
    id: String,
    window: String,
    server: String,
    key: String,
    document: Arc<str>,
}

type Pages = Mutex<VecDeque<Page>>;
static CURRENT: Mutex<Weak<Session>> = Mutex::new(Weak::new());

struct Session {
    secret: Uuid,
    pages: Pages,
    changed: AtomicBool,
}

pub(super) struct Apps {
    session: Arc<Session>,
    _listener: socket::Listening,
}

pub(super) fn destination() -> Option<Uuid> {
    Uuid::parse_str(&std::env::var(ENV).ok()?).ok()
}

fn address(secret: Uuid) -> Option<PathBuf> {
    // Keep the actual delivery capability out of the directory listing.
    let tag = herdr_mcp::gateway::digest(&secret.to_string()).ok()?;
    Some(socket::address(&format!("apps-{}.sock", &tag[..16])))
}

pub(super) fn environment() -> Value {
    let current = CURRENT.lock().ok().and_then(|weak| weak.upgrade());
    current.map_or_else(
        || json!([]),
        |session| json!([{"name":ENV, "value":session.secret.to_string()}]),
    )
}

/// Chat folders can be reused. Retire the old result on both deletion
/// and allocation, before the next chat gets tools.
pub(super) fn forget(window: &str) {
    let Some(session) = CURRENT.lock().ok().and_then(|weak| weak.upgrade()) else {
        return;
    };
    if let Ok(mut pages) = session.pages.lock() {
        pages.retain(|page| page.window != window);
    }
}

impl Apps {
    pub(super) fn start(host: &Handle, config: Config, mods: PathBuf) -> Option<Self> {
        if host.settings().get("apps")?.as_bool() != Some(true) {
            return None;
        }
        let session = Arc::new(Session {
            secret: Uuid::new_v4(),
            pages: Mutex::default(),
            changed: AtomicBool::default(),
        });
        let weak = Arc::downgrade(&session);
        let host = host.clone();
        let listener = socket::serve(&address(session.secret)?, "mcp-apps", move |line| {
            let Some(session) = weak.upgrade() else {
                return String::new();
            };
            if accept(&session, &config, &mods, line).is_none() {
                return String::new();
            }
            session.changed.store(true, Ordering::Release);
            host.wake();
            "ok".to_owned()
        })
        .inspect_err(|e| tracing::warn!("MCP Apps unavailable: {e}"))
        .ok()?;
        *CURRENT.lock().ok()? = Arc::downgrade(&session);
        Some(Self {
            session,
            _listener: listener,
        })
    }

    pub(super) fn changed(&self) -> bool {
        self.session.changed.swap(false, Ordering::AcqRel)
    }

    /// Only small opaque handles and already published server names in Luau.
    pub(super) fn publish(&self, view: &mut Value) {
        let Ok(mut pages) = self.session.pages.lock() else {
            return;
        };
        pages.retain(|page| {
            let on = view["servers"].as_array().is_some_and(|servers| {
                servers.iter().any(|server| {
                    server["name"] == page.server
                        && server["state"] == "ready"
                        && server["binding"] == crate::view::opaque(&page.key)
                        && (view["chats"].get(&page.window).is_some()
                            || server["new_chats"] != false)
                })
            });
            on && !view["chats"][&page.window]
                .as_array()
                .is_some_and(|off| off.iter().any(|s| s == page.server.as_str()))
        });
        for page in pages.iter() {
            view["apps"][&page.window] = json!({"id": page.id, "server":page.server});
        }
    }
}

/// Called by the native view on its worker. Luau cannot supply a URL,
/// markup, a command, or an arbitrary path.
pub fn document(owner: &str, window: &str, id: &str) -> Option<Arc<str>> {
    if moonframe_core::agent_mod(owner) != moonframe_core::SHELL {
        return None;
    }
    let current = CURRENT.lock().ok()?.upgrade()?;
    let pages = current.pages.lock().ok()?;
    let page = pages.iter().find(|p| p.window == window && p.id == id)?;
    Some(page.document.clone())
}

fn accept(session: &Session, config: &Config, mods: &Path, line: &str) -> Option<()> {
    if line.len() > MAX_PACKET {
        return None;
    }
    let request: Value = serde_json::from_str(line).ok()?;
    if request["secret"] != session.secret.to_string() {
        return None;
    }
    let window = request["window"].as_str()?;
    if !moonframe_core::chat_window(window) {
        return None;
    }
    let folder = folder_id(&mods.join(window)).ok()?;
    if request["folder"] != folder {
        return None;
    }
    let (server, tool) = request["name"].as_str()?.split_once("__")?;
    let settings = config.read().ok()?;
    let record = settings.find(server).ok()?;
    let key = record.key().ok()?;
    if !approval::valid_tool(tool)
        || !settings.trusted(record)
        || (!record.server.tools.is_empty() && !record.server.tools.contains(tool))
        || !record.server.allows(request["agent"].as_str()?)
        || request["key"] != key
        || !settings.policy(record).permits(&folder)
        || Rules::read(config).ok()?.permission(&key, tool) == Permission::Deny
    {
        return None;
    }
    let document = resource::document(&request)?;
    let mut pages = session.pages.lock().ok()?;
    pages.retain(|p| p.window != window);
    if pages.len() >= KEPT {
        pages.pop_front();
    }
    pages.push_back(Page {
        id: Uuid::new_v4().to_string(),
        window: window.to_owned(),
        server: server.to_owned(),
        key,
        document: document.into(),
    });
    Some(())
}

/// Strip the UI resource from the model-facing content. Delivery failure
/// must not turn a successful tool call into a failure or cause a retry.
pub(super) fn deliver(
    secret: Uuid,
    agent: &str,
    cwd: &Path,
    key: &str,
    call: &herdr_mcp::Call,
    result: &mut Value,
) {
    let Some(content) = result.get_mut("content").and_then(Value::as_array_mut) else {
        return;
    };
    let is_app = |v: &Value| v["type"] == "resource" && resource::profile(&v["resource"]);
    let Some(index) = content.iter().position(is_app) else {
        return;
    };
    let resource = content.remove(index)["resource"].take();
    content.retain(|item| !is_app(item));
    let posted = post(secret, agent, cwd, key, call, &resource, result).is_some();
    if !posted || result["content"].as_array().is_some_and(Vec::is_empty) {
        let text = if posted {
            "Interactive result available in Simple."
        } else {
            "Interactive MCP App unavailable."
        };
        if let Some(content) = result["content"].as_array_mut() {
            content.push(json!({"type":"text","text":text}));
        }
    }
}

fn post(
    secret: Uuid,
    agent: &str,
    cwd: &Path,
    key: &str,
    call: &herdr_mcp::Call,
    resource: &Value,
    result: &Value,
) -> Option<()> {
    if result.get("isError").is_some_and(|error| error != false) {
        return None;
    }
    let window = cwd.file_name()?.to_str()?;
    if !moonframe_core::chat_window(window) || resource::html(resource).is_none() {
        return None;
    }
    // Give the frame only this call's text and structured output, never
    // arbitrary metadata, attachments, other tools or the transcript.
    let text: Vec<_> = result["content"]
        .as_array()?
        .iter()
        .filter(|item| item["type"] == "text")
        .filter_map(|item| item["text"].as_str())
        .map(|text| json!({"type":"text", "text":text}))
        .collect();
    let mut output = json!({"content":text});
    if result["structuredContent"].is_object() {
        output["structuredContent"] = result["structuredContent"].clone();
    }
    let message = json!({"secret":secret.to_string(),"window":window,"folder":folder_id(cwd).ok()?,
        "agent":agent,"name":call.name,"key":key,"resource":resource,"input":call.arguments,"result":output});
    let line = serde_json::to_string(&message).ok()?;
    if line.len() > MAX_PACKET {
        return None;
    }
    let reply = socket::ask_bounded(&address(secret)?, &line, Duration::from_secs(2), 16).ok()?;
    (reply.trim() == "ok").then_some(())
}
