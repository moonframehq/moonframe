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
const REQUESTS_PER_SEC: u64 = 32;
const REFUSED_BURST: u64 = 8;
const REFUSED_PER_SEC: u64 = 4;
const REFUSED_BYTES_BURST: u64 = (3 * RESPONSE) as u64;
const REFUSED_BYTES_PER_SEC: u64 = (RESPONSE / 2) as u64;
const REPLY_BYTES_BURST: u64 = (4 * RESPONSE) as u64;
const REPLY_BYTES_PER_SEC: u64 = (2 * RESPONSE) as u64;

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
    fn message(&self, name: &str) -> Result<(Value, Option<&str>), Error> {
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
        // Loro can resolve historical ids and root containers as well. Record any
        // `cid:` target so we verify it is live and visible under `doc_lock`.
        let table = path
            .first()
            .and_then(Value::as_str)
            .filter(|id| id.starts_with("cid:"));
        let message = match self {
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
        };
        Ok((message, table))
    }
}

pub(super) struct Bucket {
    tokens: u64,
    capacity: u64,
    per_sec: u64,
    updated: Instant,
}

impl Bucket {
    pub(super) fn new(capacity: u64, per_sec: u64) -> Self {
        Self {
            tokens: capacity,
            capacity,
            per_sec,
            updated: Instant::now(),
        }
    }

    pub(super) fn take(&mut self, cost: u64) -> bool {
        let now = Instant::now();
        let elapsed = now.saturating_duration_since(self.updated);
        let added = ((u128::from(self.per_sec) * elapsed.as_nanos()) / 1_000_000_000)
            .min(u128::from(self.capacity)) as u64;
        if added > 0 {
            let next = self.tokens.saturating_add(added);
            if next >= self.capacity {
                self.tokens = self.capacity;
                self.updated = now;
            } else {
                self.tokens = next;
                let consumed_ns = (u128::from(added) * 1_000_000_000) / u128::from(self.per_sec);
                self.updated += Duration::from_nanos(consumed_ns as u64);
            }
        }
        let Some(left) = self.tokens.checked_sub(cost) else {
            return false;
        };
        self.tokens = left;
        true
    }
}

async fn send(
    writer: &mut (impl AsyncWrite + Unpin),
    editor: &mut Editor,
    revision: u64,
    outcome: Outcome,
    reply_bytes: Option<&mut Bucket>,
    refused_bytes: Option<&mut Bucket>,
) -> Result<(), Error> {
    let value = to_json(&editor.value().map_err(|_| Error::Closed)?);
    let bytes = serde_json::to_vec(&View {
        revision,
        outcome,
        value,
    })
    .map_err(|_| Error::Protocol)?;
    let len = bytes.len() as u64;
    if let Some(budget) = refused_bytes
        && !budget.take(len)
    {
        return Err(Error::Protocol);
    }
    if let Some(budget) = reply_bytes
        && !budget.take(len)
    {
        return Err(Error::Protocol);
    }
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
    let mut requests = Bucket::new(REQUESTS_PER_SEC, REQUESTS_PER_SEC);
    let mut refused = Bucket::new(REFUSED_BURST, REFUSED_PER_SEC);
    let mut refused_bytes = Bucket::new(REFUSED_BYTES_BURST, REFUSED_BYTES_PER_SEC);
    let mut reply_bytes = Bucket::new(REPLY_BYTES_BURST, REPLY_BYTES_PER_SEC);
    send(
        &mut writer,
        &mut editor,
        revision,
        Outcome::Updated,
        None,
        None,
    )
    .await?;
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
                        send(&mut writer, &mut editor, revision, Outcome::Updated, None, None).await?;
                    }
                    result = &mut request => break result?,
                }
            }
        };
        if !requests.take(1) {
            return Err(Error::Protocol);
        }
        let request: Request = serde_json::from_slice(&bytes).map_err(|_| Error::Protocol)?;
        let outcome = if request.revision != revision {
            // In particular, never retarget a positional edit after a move.
            Outcome::Stale
        } else {
            let (message, table_id) = request.edit.message(&name)?;
            let data = from_json(&message).map_err(|_| Error::Protocol)?;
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
            } else if let Some(id) = table_id
                && !editor.has_table(id).map_err(|_| Error::Closed)?
            {
                return Err(Error::Protocol);
            } else if !matches!(editor.fits_view(&data), Ok(true)) {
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
        };
        let is_refused = matches!(outcome, Outcome::Stale | Outcome::Invalid);
        if is_refused && !refused.take(1) {
            return Err(Error::Protocol);
        }
        send(
            &mut writer,
            &mut editor,
            revision,
            outcome,
            Some(&mut reply_bytes),
            is_refused.then_some(&mut refused_bytes),
        )
        .await?;
    }
}
