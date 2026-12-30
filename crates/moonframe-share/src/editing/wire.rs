//! Only the current fields cross a tunnel. A request cannot choose a mod,
//! document, peer id, provider command, or supply a Loro snapshot or delta.

use {
    crate::editing::Error,
    moonframe_providers::{from_json, to_json},
    moonframe_sync::provider::editing::{Change, Editor},
    serde::{Deserialize, Serialize},
    serde_json::{Value, json},
    sheprd_share::gateway::io,
    std::{sync::Arc, time::Duration},
    tokio::{
        io::{AsyncRead, AsyncWrite},
        sync::Mutex,
        time::{Instant, timeout},
    },
};

pub(super) const HELLO: &[u8] = b"simple/edit/1";
pub(super) const DEADLINE: Duration = Duration::from_secs(10);
pub(super) const REQUEST: usize = 64 << 10;
pub(super) const RESPONSE: usize = 2 << 20;

/// Paths use the provider's one-based list positions or visible row ids.
#[derive(Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Edit {
    // keep-sorted start
    Insert {
        path: Vec<Value>,
        value: Value,
        at: Option<usize>,
    },
    Move {
        path: Vec<Value>,
        from: usize,
        to: usize,
    },
    Remove {
        path: Vec<Value>,
    },
    Set {
        path: Vec<Value>,
        value: Value,
    },
    // keep-sorted end
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    pub revision: u64,
    pub edit: Edit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    // keep-sorted start
    Applied,
    Invalid,
    Stale,
    Updated,
    // keep-sorted end
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct View {
    pub revision: u64,
    pub outcome: Outcome,
    pub value: Value,
}

impl Edit {
    fn message(&self, name: &str, current: &Value) -> Result<Value, Error> {
        let path = match self {
            Self::Set { path, .. }
            | Self::Insert { path, .. }
            | Self::Remove { path }
            | Self::Move { path, .. } => path,
        };
        if path.is_empty() || path.len() > 32 || path.iter().any(|p| !p.is_string() && !p.is_u64())
        {
            return Err(Error::Protocol);
        }
        // Loro can resolve historical ids and root containers as well. Only
        // a table id actually present in the projected view is addressable.
        if let Some(id) = path.first().and_then(Value::as_str)
            && id.starts_with("cid:")
            && !visible(current, id)
        {
            return Err(Error::Protocol);
        }
        Ok(match self {
            Self::Set { path, value } => json!({"doc":name, "set":path, "value":value}),
            Self::Insert { path, value, at } => {
                let mut msg = json!({"doc":name, "insert":path, "value":value});
                if let Some(at) = at {
                    msg["at"] = json!(at);
                }
                msg
            },
            Self::Move { path, from, to } => json!({"doc":name, "move":path, "from":from,"to":to}),
            Self::Remove { path } => json!({"doc":name, "remove":path}),
        })
    }
}

fn visible(value: &Value, id: &str) -> bool {
    match value {
        Value::Object(fields) => {
            fields.get("_id").and_then(Value::as_str) == Some(id)
                || fields.values().any(|child| visible(child, id))
        },
        Value::Array(items) => items.iter().any(|child| visible(child, id)),
        _ => false,
    }
}

async fn send(
    writer: &mut (impl AsyncWrite + Unpin),
    editor: &mut Editor,
    revision: u64,
    outcome: Outcome,
) -> Result<(), Error> {
    let value = to_json(&editor.value().map_err(|_| Error::Closed)?);
    let bytes = serde_json::to_vec(&View {
        revision,
        outcome,
        value,
    })
    .map_err(|_| Error::Protocol)?;
    timeout(DEADLINE, io::write(writer, &bytes, RESPONSE))
        .await
        .map_err(|_| Error::Timeout)??;
    Ok(())
}

// Never cancel a partially read frame to send a live update. The read stays
// pinned until the entire request has arrived or the session ends.
pub(super) async fn serve(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    mut editor: Editor,
    name: String,
    doc_lock: Arc<Mutex<()>>,
) -> Result<(), Error> {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let mut revision = 1;
    let mut window = Instant::now();
    let mut requests = 0;
    send(&mut writer, &mut editor, revision, Outcome::Updated).await?;
    loop {
        let bytes = {
            let request = io::read(&mut reader, REQUEST);
            tokio::pin!(request);
            loop {
                tokio::select! {
                    biased;
                    change = editor.next_change() => {
                        if change != Ok(Change::Updated) { return Err(Error::Closed); }
                        revision += 1;
                        send(&mut writer, &mut editor, revision, Outcome::Updated).await?;
                    }
                    result = &mut request => break result?,
                }
            }
        };
        if window.elapsed() >= Duration::from_secs(1) {
            window = Instant::now();
            requests = 0;
        }
        requests += 1;
        if requests > 32 {
            return Err(Error::Protocol);
        }
        let request: Request = serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)?;
        let outcome = if request.revision != revision {
            // In particular, never retarget a positional edit after a move.
            Outcome::Stale
        } else {
            // Serialize per-document guest submissions so two concurrent guests
            // near MAX_VIEW_BYTES see each other's accepted changes rather than
            // both passing fits_view against a stale view. Never hold this
            // across network reads or writes.
            let _guard = doc_lock.lock().await;
            while let Some(change) = editor.receive(Duration::ZERO).map_err(|_| Error::Closed)? {
                if change != Change::Updated {
                    return Err(Error::Closed);
                }
                revision += 1;
            }
            if request.revision != revision {
                Outcome::Stale
            } else {
                let current = to_json(&editor.value().map_err(|_| Error::Closed)?);
                let message = request.edit.message(&name, &current)?;
                let data = from_json(&message).map_err(|_| Error::Protocol)?;
                if !matches!(editor.fits_view(&data), Ok(true)) {
                    Outcome::Invalid
                } else {
                    match editor.edit(&data) {
                        Err(_) => Outcome::Invalid,
                        Ok(false) => Outcome::Applied,
                        Ok(true) => {
                            // Wait for the owner's merge before acknowledging. Other
                            // participants' concurrent changes go into this same view.
                            timeout(DEADLINE, async {
                                loop {
                                    match editor.next_change().await {
                                        Ok(Change::Accepted) => return Ok(()),
                                        Ok(Change::Updated) => {},
                                        _ => return Err(Error::Closed),
                                    }
                                }
                            })
                            .await
                            .map_err(|_| Error::Timeout)??;
                            revision += 1;
                            Outcome::Applied
                        },
                    }
                }
            }
        };
        send(&mut writer, &mut editor, revision, outcome).await?;
    }
}
