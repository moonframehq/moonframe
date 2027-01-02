#[cfg(test)]
mod tests;

use {
    super::*,
    std::collections::{BTreeMap, BTreeSet},
};

pub(super) struct Catalog(BTreeMap<String, (V, jsonschema::Validator, jsonschema::Validator)>);
impl Catalog {
    pub fn load() -> Result<Self> {
        let mut tools = BTreeMap::new();
        for t in serde_json::from_str::<Vec<V>>(include_str!("../catalog.json"))? {
            let input = jsonschema::options()
                .should_validate_formats(true)
                .build(&t["inputSchema"])?;
            let output = jsonschema::options()
                .should_validate_formats(true)
                .build(&t["outputSchema"])?;
            let name = t["name"].as_str().context("missing scheduler tool name")?;
            ensure!(!tools.contains_key(name), "duplicate scheduler tool {name}");
            tools.insert(name.to_owned(), (t, input, output));
        }
        Ok(Self(tools))
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Phase {
    // keep-sorted start
    AwaitingInitialized,
    New,
    Ready,
    // keep-sorted end
}

const MAX_RESOURCE_URI_BYTES: usize = 512;
const MAX_SUBSCRIPTIONS: usize = 128;

pub(super) struct Session {
    token: String,
    role: Role,
    scope: String,
    binding: String,
    phase: Phase,
    subscriptions: BTreeSet<String>,
    seen: i64,
}

pub(super) fn error(id: &V, code: i64, message: &str) -> V {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn failure(e: &anyhow::Error) -> V {
    let s = e.to_string();
    let code = match s.as_str() {
        "invalid" | "denied" | "not_found" | "conflict" | "unsupported" | "offline" | "expired"
        | "cursor_gap" | "rate_limited" | "busy" | "stale_lease" | "invalid_transition"
        | "request_reused" | "full" => s.as_str(),
        _ => "unknown",
    };
    json!({"code":code,"message":code.replace('_'," "),"retryable":matches!(code,"busy"|"rate_limited"|"offline")})
}

impl Session {
    pub fn connect(db: &Connection, secret: &str, channel: Channel) -> Result<Self> {
        let token = digest(secret);
        let session = db.query_row(
            "SELECT role,scope,binding FROM grants WHERE token=?",
            [&token],
            |r| {
                Ok(Self {
                    role: r.get(0)?,
                    scope: r.get(1)?,
                    binding: r.get(2)?,
                    phase: Phase::New,
                    subscriptions: BTreeSet::new(),
                    seen: 0,
                    token: token.clone(),
                })
            },
        )?;
        ensure!(channel == session.role.channel(), "denied");
        Ok(session)
    }

    fn valid(&self, db: &Connection) -> Result<()> {
        ensure!(
            db.prepare("SELECT 1 FROM grants WHERE token=? AND role=?")?
                .exists(params![self.token, self.role])?,
            "denied"
        );
        if !self.binding.is_empty() {
            ensure!(
                db.prepare("SELECT 1 FROM records WHERE scope=? AND kind='binding' AND key=?")?
                    .exists(params![self.scope, self.binding])?,
                "denied"
            );
        }
        Ok(())
    }

    pub fn hints(&mut self, db: &Connection) -> Result<Vec<V>> {
        self.valid(db)?;
        if self.phase != Phase::Ready || self.role == Role::Admin {
            return Ok(vec![]);
        }
        let s = Store {
            db,
            scope: &self.scope,
            now: 0,
        };
        let latest = s.latest()?;
        if latest == self.seen {
            return Ok(vec![]);
        }
        let jobs_changed = self.role == Role::Agent && db.prepare(
            "SELECT 1 FROM events WHERE scope=? AND n>? AND json_extract(body,'$.topic')='job.updated'"
        )?.exists(params![self.scope, self.seen])?;
        self.seen = latest;
        let mut hints = vec![];
        if jobs_changed {
            hints.push(json!({"jsonrpc":"2.0","method":"notifications/resources/list_changed"}))
        }
        for uri in &self.subscriptions {
            if jobs_changed || uri.starts_with("schedule://subscriptions/") {
                hints.push(json!({"jsonrpc":"2.0","method":"notifications/resources/updated","params":{"uri":uri}}))
            }
        }
        Ok(hints)
    }

    pub fn request(
        &mut self,
        db: &mut Connection,
        catalog: &Catalog,
        v: V,
        now: i64,
    ) -> Result<Option<V>> {
        self.valid(db)?;
        if self.role == Role::Admin {
            let scope = text(&v, "scope");
            ensure!(!scope.is_empty() && scope.len() <= 128, "invalid");
            let tx = db.transaction()?;
            let s = Store {
                db: &tx,
                scope,
                now,
            };
            return Ok(Some(match s.admin(text(&v, "operation"), &v["args"]) {
                Ok(data) => {
                    tx.commit()?;
                    json!({"ok":true,"data":data})
                },
                Err(e) => json!({"ok":false,"error":failure(&e)}),
            }));
        }
        let method = text(&v, "method");
        let id = &v["id"];
        if v["jsonrpc"] != "2.0"
            || method.is_empty()
            || (v.get("id").is_some() && !id.is_string() && !id.is_i64() && !id.is_u64())
        {
            return Ok(Some(error(&V::Null, -32600, "Invalid request")));
        }
        if v.get("id").is_none() {
            if self.phase == Phase::AwaitingInitialized && method == "notifications/initialized" {
                self.phase = Phase::Ready;
                self.seen = Store {
                    db,
                    scope: &self.scope,
                    now,
                }
                .latest()?;
            }
            return Ok(None);
        }
        let p = &v["params"];
        let bad = || Ok(Some(error(id, -32602, "Invalid parameters")));
        let tx = db.transaction()?;
        let s = Store {
            db: &tx,
            scope: &self.scope,
            now,
        };
        let stream = s.stream(&self.token);
        let uri = format!("schedule://subscriptions/{stream}/events");
        let result = match method {
            "ping" => json!({}),
            "initialize" if self.phase == Phase::New => {
                if !p["protocolVersion"].is_string()
                    || !p["capabilities"].is_object()
                    || !p["clientInfo"].is_object()
                {
                    return bad();
                }
                self.phase = Phase::AwaitingInitialized;
                json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{"listChanged":false},"resources":{"subscribe":true,"listChanged":true}},
                    "serverInfo":{"name":"moonframe-scheduler","version":env!("CARGO_PKG_VERSION")}})
            },
            _ if self.phase != Phase::Ready => {
                return Ok(Some(error(id, -32600, "Initialize first")));
            },
            "tools/list" => {
                json!({"tools":catalog.0.iter().filter(|(name,_)|self.role.permits(name)).map(|(_,v)|&v.0).collect::<Vec<_>>()})
            },
            "tools/call" => {
                let name = text(p, "name");
                let Some((_, input, output)) =
                    catalog.0.get(name).filter(|_| self.role.permits(name))
                else {
                    return bad();
                };
                let empty = json!({});
                let a = p.get("arguments").unwrap_or(&empty);
                if a.to_string().len() > 65536 || !input.is_valid(a) {
                    return bad();
                }
                let result = s.call(&self.token, &self.binding, name, a);
                let body = match result {
                    Ok(data) => json!({"ok":true,"data":data}),
                    Err(e) => {
                        let mut err = failure(&e);
                        if err["code"] == "cursor_gap" {
                            err["snapshot_cursor"] = json!(format!("{stream}.{}", s.latest()?))
                        }
                        json!({"ok":false,"error":err})
                    },
                };
                if !output.is_valid(&body) {
                    return Ok(Some(error(id, -32603, "Invalid server result")));
                }
                let out = json!({"structuredContent":body,"isError":body["ok"]==false,"content":[{"type":"text","text":body.to_string()}]});
                if out.to_string().len() > 900_000 {
                    return Ok(Some(error(id, -32603, "Result too large")));
                }
                if body["ok"] == true {
                    tx.commit()?
                }
                return Ok(Some(json!({"jsonrpc":"2.0","id":id,"result":out})));
            },
            "resources/list" => {
                let mut items =
                    vec![json!({"name":"Changes","uri":uri,"mimeType":"application/json"})];
                if self.role == Role::Agent {
                    for j in s.rows("job")? {
                        if j["state"] == JobState::Deleted {
                            continue;
                        }
                        items.push(json!({"name":j["plan"]["title"],"uri":format!("schedule://jobs/{}",text(&j,"job_id")),"mimeType":"application/json"}));
                    }
                }
                json!({"resources":items})
            },
            "resources/templates/list" => json!({"resourceTemplates":[]}),
            "resources/read" | "resources/subscribe" | "resources/unsubscribe" => {
                let Some(target) = p["uri"].as_str() else {
                    return bad();
                };
                if target.len() > MAX_RESOURCE_URI_BYTES {
                    return bad();
                }
                let body = if target == uri {
                    json!({"subscription_id":stream,"sequence":s.latest()?})
                } else if let Some(key) = target.strip_prefix("schedule://jobs/")
                    && self.role == Role::Agent
                    && let Ok(detail) = s.detail(key)
                    && detail["job"]["state"] != JobState::Deleted
                {
                    detail
                } else {
                    return Ok(Some(error(id, -32002, "Resource not found")));
                };
                match method {
                    "resources/subscribe" => {
                        if self.subscriptions.len() >= MAX_SUBSCRIPTIONS {
                            return bad();
                        }
                        self.subscriptions.insert(target.to_owned());
                        json!({})
                    },
                    "resources/unsubscribe" => {
                        self.subscriptions.remove(target);
                        json!({})
                    },
                    _ => {
                        json!({"contents":[{"uri":target,"mimeType":"application/json","text":body.to_string()}]})
                    },
                }
            },
            _ => return Ok(Some(error(id, -32601, "Method not found"))),
        };
        Ok(Some(json!({"jsonrpc":"2.0","id":id,"result":result})))
    }
}
