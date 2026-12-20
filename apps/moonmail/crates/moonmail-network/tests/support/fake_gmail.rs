//! Stateful offline fake Gmail REST v1 HTTP server for conformance tests.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use {
    base64::Engine,
    serde_json::{Value, json},
    std::{
        collections::{BTreeMap, VecDeque},
        io::{BufRead, BufReader, Read, Write},
        net::{SocketAddr, TcpListener, TcpStream},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
        thread,
        time::Duration,
    },
};

#[derive(Clone, Debug)]
pub struct RecordedRequest {
    pub method: String,
    pub path: String,
    pub query: String,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct FakeLabel {
    pub id: String,
    pub name: String,
    pub label_type: String,
}

#[derive(Clone, Debug)]
pub struct FakeMessage {
    pub id: String,
    pub thread_id: String,
    pub label_ids: Vec<String>,
    pub internal_date_ms: i64,
    pub snippet: String,
    pub raw: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct FakeDraft {
    pub id: String,
    pub message_id: String,
    pub thread_id: String,
    pub raw: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct SentRecord {
    pub id: String,
    pub thread_id: Option<String>,
    pub raw: Vec<u8>,
}

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub history_id: u64,
    pub messages_added: Vec<(String, String)>,
    pub messages_deleted: Vec<(String, String)>,
    pub labels_added: Vec<(String, String, Vec<String>)>,
    pub labels_removed: Vec<(String, String, Vec<String>)>,
}

pub struct FakeState {
    pub email: String,
    pub valid_token: String,
    pub history_id: u64,
    pub min_history_id: u64,
    pub expiry_status: u16,
    pub page_size: usize,
    pub labels: Vec<FakeLabel>,
    pub messages: BTreeMap<String, FakeMessage>,
    pub drafts: BTreeMap<String, FakeDraft>,
    pub history: Vec<HistoryEntry>,
    pub sent: Vec<SentRecord>,
    pub injected_responses: VecDeque<(u16, Option<String>)>,
    pub requests: Vec<RecordedRequest>,
    pub mutations: Vec<RecordedRequest>,
    pub next_label_seq: u64,
    pub next_msg_seq: u64,
    pub next_draft_seq: u64,
}

impl FakeState {
    pub fn new(email: &str, token: &str) -> Self {
        let labels = [
            ("INBOX", "INBOX", "system"),
            ("SENT", "SENT", "system"),
            ("DRAFT", "DRAFT", "system"),
            ("SPAM", "SPAM", "system"),
            ("TRASH", "TRASH", "system"),
            ("STARRED", "STARRED", "system"),
            ("UNREAD", "UNREAD", "system"),
            ("IMPORTANT", "IMPORTANT", "system"),
            ("CATEGORY_PERSONAL", "CATEGORY_PERSONAL", "system"),
        ]
        .into_iter()
        .map(|(id, name, label_type)| FakeLabel {
            id: id.into(),
            name: name.into(),
            label_type: label_type.into(),
        })
        .collect();
        Self {
            email: email.into(),
            valid_token: token.into(),
            history_id: 100,
            min_history_id: 1,
            expiry_status: 404,
            page_size: 50,
            labels,
            messages: BTreeMap::new(),
            drafts: BTreeMap::new(),
            history: Vec::new(),
            sent: Vec::new(),
            injected_responses: VecDeque::new(),
            requests: Vec::new(),
            mutations: Vec::new(),
            next_label_seq: 1,
            next_msg_seq: 1,
            next_draft_seq: 1,
        }
    }

    pub fn add_user_label(&mut self, id: &str, name: &str) {
        self.labels.push(FakeLabel {
            id: id.into(),
            name: name.into(),
            label_type: "user".into(),
        });
    }

    pub fn add_message(&mut self, msg: FakeMessage, record_history: bool) {
        let id = msg.id.clone();
        let tid = msg.thread_id.clone();
        self.messages.insert(id.clone(), msg);
        if record_history {
            self.history_id += 1;
            self.history.push(HistoryEntry {
                history_id: self.history_id,
                messages_added: vec![(id, tid)],
                messages_deleted: Vec::new(),
                labels_added: Vec::new(),
                labels_removed: Vec::new(),
            });
        }
    }

    pub fn update_labels(&mut self, id: &str, add: &[&str], remove: &[&str], record_history: bool) {
        if let Some(msg) = self.messages.get_mut(id) {
            for label in add {
                if !msg.label_ids.iter().any(|l| l == label) {
                    msg.label_ids.push((*label).to_owned());
                }
            }
            for label in remove {
                msg.label_ids.retain(|l| l != label);
            }
            let tid = msg.thread_id.clone();
            if record_history {
                self.history_id += 1;
                self.history.push(HistoryEntry {
                    history_id: self.history_id,
                    messages_added: Vec::new(),
                    messages_deleted: Vec::new(),
                    labels_added: if add.is_empty() {
                        Vec::new()
                    } else {
                        vec![(
                            id.to_owned(),
                            tid.clone(),
                            add.iter().map(|s| (*s).to_owned()).collect(),
                        )]
                    },
                    labels_removed: if remove.is_empty() {
                        Vec::new()
                    } else {
                        vec![(
                            id.to_owned(),
                            tid,
                            remove.iter().map(|s| (*s).to_owned()).collect(),
                        )]
                    },
                });
            }
        }
    }

    pub fn delete_message(&mut self, id: &str, record_history: bool) {
        if let Some(removed) = self.messages.remove(id)
            && record_history
        {
            self.history_id += 1;
            self.history.push(HistoryEntry {
                history_id: self.history_id,
                messages_added: Vec::new(),
                messages_deleted: vec![(removed.id, removed.thread_id)],
                labels_added: Vec::new(),
                labels_removed: Vec::new(),
            });
        }
    }
}

pub struct FakeGmailServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    pub state: Arc<Mutex<FakeState>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl FakeGmailServer {
    pub fn start(email: &str, token: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let state = Arc::new(Mutex::new(FakeState::new(email, token)));
        let stop_flag = Arc::clone(&stop);
        let shared = Arc::clone(&state);
        let worker = thread::spawn(move || {
            while let Ok((stream, _)) = listener.accept() {
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                handle_connection(stream, &shared);
            }
        });
        Self {
            addr,
            stop,
            state,
            worker: Some(worker),
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}/gmail/v1/users/me", self.addr)
    }

    pub fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state.lock().unwrap()
    }

    pub fn with_state<R>(&self, f: impl FnOnce(&mut FakeState) -> R) -> R {
        let mut st = self.lock();
        f(&mut st)
    }
}

impl Drop for FakeGmailServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn handle_connection(mut stream: TcpStream, state: &Arc<Mutex<FakeState>>) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("").to_owned();
    let mut content_len = 0usize;
    let mut auth_header = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse().unwrap_or(0);
            } else if k.eq_ignore_ascii_case("authorization") {
                auth_header = v.trim().to_owned();
            }
        }
    }
    let mut body = vec![0u8; content_len];
    if content_len > 0 && reader.read_exact(&mut body).is_err() {
        return;
    }
    let (path, query) = target
        .split_once('?')
        .map_or((target.as_str(), ""), |(p, q)| (p, q));
    let (status, extra_header, response_body) =
        route(state, &method, path, query, &auth_header, &body);
    let mut header_block = format!(
        "HTTP/1.1 {status} Status\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n",
        response_body.len()
    );
    if let Some((k, v)) = extra_header {
        header_block.push_str(&format!("{k}: {v}\r\n"));
    }
    header_block.push_str("\r\n");
    let _ = stream.write_all(header_block.as_bytes());
    let _ = stream.write_all(&response_body);
}

fn parse_query(query: &str) -> Vec<(String, String)> {
    url::form_urlencoded::parse(query.as_bytes())
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect()
}

fn route(
    shared: &Arc<Mutex<FakeState>>,
    method: &str,
    path: &str,
    query: &str,
    auth: &str,
    body: &[u8],
) -> (u16, Option<(&'static str, String)>, Vec<u8>) {
    let mut st = shared.lock().unwrap();
    let rec = RecordedRequest {
        method: method.to_owned(),
        path: path.to_owned(),
        query: query.to_owned(),
        body: body.to_vec(),
    };
    st.requests.push(rec.clone());
    if method != "GET" {
        st.mutations.push(rec);
    }

    let expected_auth = format!("Bearer {}", st.valid_token);
    if auth != expected_auth {
        return (
            401,
            None,
            json!({"error":{"code":401,"message":"Invalid Credentials"}})
                .to_string()
                .into_bytes(),
        );
    }

    if let Some((code, retry_after)) = st.injected_responses.pop_front() {
        let hdr = retry_after.map(|v| ("Retry-After", v));
        return (
            code,
            hdr,
            json!({"error":{"code":code,"message":"Injected fault"}})
                .to_string()
                .into_bytes(),
        );
    }

    let Some(rest) = path.strip_prefix("/gmail/v1/users/me") else {
        return (404, None, b"{}".to_vec());
    };
    let params = parse_query(query);
    let param = |key: &str| {
        params
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };

    match (method, rest) {
        ("GET", "/profile") => (
            200,
            None,
            json!({
                "emailAddress": st.email,
                "historyId": st.history_id.to_string(),
                "messagesTotal": st.messages.len(),
            })
            .to_string()
            .into_bytes(),
        ),
        ("GET", "/labels") => {
            let labels: Vec<Value> = st
                .labels
                .iter()
                .map(|l| json!({"id": l.id, "name": l.name, "type": l.label_type}))
                .collect();
            (
                200,
                None,
                json!({"labels": labels}).to_string().into_bytes(),
            )
        },
        ("POST", "/labels") => {
            let req: Value = serde_json::from_slice(body).unwrap_or_default();
            let name = req["name"].as_str().unwrap_or("").to_owned();
            let id = format!("Label_{}", st.next_label_seq);
            st.next_label_seq += 1;
            let label = FakeLabel {
                id: id.clone(),
                name: name.clone(),
                label_type: "user".into(),
            };
            st.labels.push(label);
            (
                200,
                None,
                json!({"id": id, "name": name, "type": "user"})
                    .to_string()
                    .into_bytes(),
            )
        },
        ("PATCH", p) if p.starts_with("/labels/") => {
            let id = &p["/labels/".len()..];
            let req: Value = serde_json::from_slice(body).unwrap_or_default();
            let new_name = req["name"].as_str().unwrap_or("").to_owned();
            if let Some(label) = st.labels.iter_mut().find(|l| l.id == id) {
                label.name = new_name.clone();
                (
                    200,
                    None,
                    json!({"id": label.id, "name": label.name, "type": label.label_type})
                        .to_string()
                        .into_bytes(),
                )
            } else {
                (404, None, b"{}".to_vec())
            }
        },
        ("DELETE", p) if p.starts_with("/labels/") => {
            let id = &p["/labels/".len()..];
            let before = st.labels.len();
            st.labels.retain(|l| l.id != id);
            if st.labels.len() == before {
                (404, None, b"{}".to_vec())
            } else {
                (204, None, Vec::new())
            }
        },
        ("GET", "/messages") => {
            let after_ts: Option<i64> = param("q").and_then(|q| {
                q.split_whitespace()
                    .find_map(|tok| tok.strip_prefix("after:"))
                    .and_then(|v| v.parse::<i64>().ok())
            });
            let before_ts: Option<i64> = param("q").and_then(|q| {
                q.split_whitespace()
                    .find_map(|tok| tok.strip_prefix("before:"))
                    .and_then(|v| v.parse::<i64>().ok())
            });
            let label_filter = param("labelIds");
            let include_spam_trash = param("includeSpamTrash") == Some("true");
            let mut matching: Vec<&FakeMessage> = st
                .messages
                .values()
                .filter(|m| {
                    if !include_spam_trash
                        && label_filter.is_none()
                        && (m.label_ids.iter().any(|l| l == "TRASH" || l == "SPAM"))
                    {
                        return false;
                    }
                    if let Some(lbl) = label_filter
                        && !m.label_ids.iter().any(|l| l == lbl)
                    {
                        return false;
                    }
                    if let Some(after) = after_ts
                        && (m.internal_date_ms / 1000) < after
                    {
                        return false;
                    }
                    if let Some(before) = before_ts
                        && (m.internal_date_ms / 1000) > before
                    {
                        return false;
                    }
                    true
                })
                .collect();
            matching.sort_by_key(|a| std::cmp::Reverse(a.internal_date_ms));
            let offset: usize = param("pageToken").and_then(|t| t.parse().ok()).unwrap_or(0);
            let limit = param("maxResults")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(500)
                .min(st.page_size);
            let slice = matching
                .iter()
                .skip(offset)
                .take(limit)
                .map(|m| json!({"id": m.id, "threadId": m.thread_id}))
                .collect::<Vec<_>>();
            let next_token =
                (offset + slice.len() < matching.len()).then(|| (offset + slice.len()).to_string());
            let mut resp = json!({
                "messages": slice,
                "resultSizeEstimate": matching.len(),
            });
            if let Some(tok) = next_token {
                resp["nextPageToken"] = json!(tok);
            }
            (200, None, resp.to_string().into_bytes())
        },
        ("POST", "/messages/send") => {
            let req: Value = serde_json::from_slice(body).unwrap_or_default();
            let raw_b64 = req["raw"].as_str().unwrap_or("");
            let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(raw_b64.trim_end_matches('='))
                .unwrap_or_default();
            let req_tid = req["threadId"].as_str().map(str::to_owned);
            let id = format!("sent_{}", st.next_msg_seq);
            st.next_msg_seq += 1;
            let tid = req_tid
                .clone()
                .unwrap_or_else(|| format!("thread_{}", st.next_msg_seq));
            st.sent.push(SentRecord {
                id: id.clone(),
                thread_id: req_tid,
                raw: raw.clone(),
            });
            let now_ms = time::OffsetDateTime::now_utc().unix_timestamp() * 1000;
            st.add_message(
                FakeMessage {
                    id: id.clone(),
                    thread_id: tid.clone(),
                    label_ids: vec!["SENT".into()],
                    internal_date_ms: now_ms,
                    snippet: "Sent".into(),
                    raw,
                },
                true,
            );
            (
                200,
                None,
                json!({"id": id, "threadId": tid, "labelIds": ["SENT"]})
                    .to_string()
                    .into_bytes(),
            )
        },
        ("POST", p) if p.starts_with("/messages/") && p.ends_with("/modify") => {
            let id = &p["/messages/".len()..p.len() - "/modify".len()];
            let req: Value = serde_json::from_slice(body).unwrap_or_default();
            let add: Vec<String> = req["addLabelIds"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            let remove: Vec<String> = req["removeLabelIds"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default();
            if !st.messages.contains_key(id) {
                return (404, None, b"{}".to_vec());
            }
            let add_refs: Vec<&str> = add.iter().map(String::as_str).collect();
            let rem_refs: Vec<&str> = remove.iter().map(String::as_str).collect();
            st.update_labels(id, &add_refs, &rem_refs, true);
            let msg = st.messages.get(id).unwrap();
            (
                200,
                None,
                serialize_message(msg, "minimal").to_string().into_bytes(),
            )
        },
        ("POST", p) if p.starts_with("/messages/") && p.ends_with("/trash") => {
            let id = &p["/messages/".len()..p.len() - "/trash".len()];
            if !st.messages.contains_key(id) {
                return (404, None, b"{}".to_vec());
            }
            st.update_labels(id, &["TRASH"], &["INBOX"], true);
            let msg = st.messages.get(id).unwrap();
            (
                200,
                None,
                serialize_message(msg, "minimal").to_string().into_bytes(),
            )
        },
        ("POST", p) if p.starts_with("/messages/") && p.ends_with("/untrash") => {
            let id = &p["/messages/".len()..p.len() - "/untrash".len()];
            if !st.messages.contains_key(id) {
                return (404, None, b"{}".to_vec());
            }
            st.update_labels(id, &[], &["TRASH"], true);
            let msg = st.messages.get(id).unwrap();
            (
                200,
                None,
                serialize_message(msg, "minimal").to_string().into_bytes(),
            )
        },
        ("DELETE", p) if p.starts_with("/messages/") => {
            let id = &p["/messages/".len()..];
            if !st.messages.contains_key(id) {
                return (404, None, b"{}".to_vec());
            }
            st.delete_message(id, true);
            (204, None, Vec::new())
        },
        ("GET", p) if p.starts_with("/messages/") => {
            let id = &p["/messages/".len()..];
            let format = param("format").unwrap_or("full");
            match st.messages.get(id) {
                Some(msg) => (
                    200,
                    None,
                    serialize_message(msg, format).to_string().into_bytes(),
                ),
                None => (404, None, b"{}".to_vec()),
            }
        },
        ("GET", "/history") => {
            let start: u64 = param("startHistoryId")
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            if start < st.min_history_id {
                return (
                    st.expiry_status,
                    None,
                    json!({"error":{"code":st.expiry_status,"message":"Start historyId expired"}})
                        .to_string()
                        .into_bytes(),
                );
            }
            let entries: Vec<Value> = st
                .history
                .iter()
                .filter(|h| h.history_id > start)
                .map(|h| {
                    json!({
                        "id": h.history_id.to_string(),
                        "messagesAdded": h.messages_added.iter().map(|(id, tid)| json!({"message":{"id":id,"threadId":tid}})).collect::<Vec<_>>(),
                        "messagesDeleted": h.messages_deleted.iter().map(|(id, tid)| json!({"message":{"id":id,"threadId":tid}})).collect::<Vec<_>>(),
                        "labelsAdded": h.labels_added.iter().map(|(id, tid, lbls)| json!({"message":{"id":id,"threadId":tid},"labelIds":lbls})).collect::<Vec<_>>(),
                        "labelsRemoved": h.labels_removed.iter().map(|(id, tid, lbls)| json!({"message":{"id":id,"threadId":tid},"labelIds":lbls})).collect::<Vec<_>>(),
                    })
                })
                .collect();
            (
                200,
                None,
                json!({
                    "history": entries,
                    "historyId": st.history_id.to_string(),
                })
                .to_string()
                .into_bytes(),
            )
        },
        ("GET", "/drafts") => {
            let drafts: Vec<Value> = st
                .drafts
                .values()
                .map(|d| json!({"id": d.id, "message": {"id": d.message_id, "threadId": d.thread_id}}))
                .collect();
            (
                200,
                None,
                json!({"drafts": drafts}).to_string().into_bytes(),
            )
        },
        ("POST", "/drafts") => {
            let req: Value = serde_json::from_slice(body).unwrap_or_default();
            let raw_b64 = req["message"]["raw"].as_str().unwrap_or("");
            let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(raw_b64.trim_end_matches('='))
                .unwrap_or_default();
            let tid = req["message"]["threadId"]
                .as_str()
                .unwrap_or("draft_thread")
                .to_owned();
            let id = format!("draft_{}", st.next_draft_seq);
            let msg_id = format!("draft_msg_{}", st.next_draft_seq);
            st.next_draft_seq += 1;
            st.drafts.insert(
                id.clone(),
                FakeDraft {
                    id: id.clone(),
                    message_id: msg_id.clone(),
                    thread_id: tid.clone(),
                    raw,
                },
            );
            (
                200,
                None,
                json!({"id": id, "message": {"id": msg_id, "threadId": tid}})
                    .to_string()
                    .into_bytes(),
            )
        },
        ("POST", "/drafts/send") => {
            let req: Value = serde_json::from_slice(body).unwrap_or_default();
            let id = req["id"].as_str().unwrap_or("");
            let Some(draft) = st.drafts.remove(id) else {
                return (404, None, b"{}".to_vec());
            };
            let sent_id = format!("sent_{}", st.next_msg_seq);
            st.next_msg_seq += 1;
            st.sent.push(SentRecord {
                id: sent_id.clone(),
                thread_id: Some(draft.thread_id.clone()),
                raw: draft.raw,
            });
            (
                200,
                None,
                json!({"id": sent_id, "threadId": draft.thread_id, "labelIds": ["SENT"]})
                    .to_string()
                    .into_bytes(),
            )
        },
        ("PUT", p) if p.starts_with("/drafts/") => {
            let id = &p["/drafts/".len()..];
            let req: Value = serde_json::from_slice(body).unwrap_or_default();
            let raw_b64 = req["message"]["raw"].as_str().unwrap_or("");
            let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(raw_b64.trim_end_matches('='))
                .unwrap_or_default();
            let next_msg_id = format!("draft_msg_{}", st.next_draft_seq);
            st.next_draft_seq += 1;
            let Some(draft) = st.drafts.get_mut(id) else {
                return (404, None, b"{}".to_vec());
            };
            draft.raw = raw;
            draft.message_id = next_msg_id;
            if let Some(tid) = req["message"]["threadId"].as_str() {
                draft.thread_id = tid.to_owned();
            }
            (
                200,
                None,
                json!({"id": draft.id, "message": {"id": draft.message_id, "threadId": draft.thread_id}})
                    .to_string()
                    .into_bytes(),
            )
        },
        ("DELETE", p) if p.starts_with("/drafts/") => {
            let id = &p["/drafts/".len()..];
            if st.drafts.remove(id).is_some() {
                (204, None, Vec::new())
            } else {
                (404, None, b"{}".to_vec())
            }
        },
        ("GET", p) if p.starts_with("/drafts/") => {
            let id = &p["/drafts/".len()..];
            match st.drafts.get(id) {
                Some(d) => (
                    200,
                    None,
                    json!({
                        "id": d.id,
                        "message": {
                            "id": d.message_id,
                            "threadId": d.thread_id,
                            "raw": base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&d.raw),
                        }
                    })
                    .to_string()
                    .into_bytes(),
                ),
                None => (404, None, b"{}".to_vec()),
            }
        },
        _ => (404, None, b"{}".to_vec()),
    }
}

fn serialize_message(msg: &FakeMessage, format: &str) -> Value {
    let mut base = json!({
        "id": msg.id,
        "threadId": msg.thread_id,
        "labelIds": msg.label_ids,
        "snippet": msg.snippet,
        "internalDate": msg.internal_date_ms.to_string(),
        "sizeEstimate": msg.raw.len(),
    });
    if format == "raw" {
        base["raw"] = json!(base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&msg.raw));
    } else if format == "metadata" {
        let mut headers = Vec::new();
        if let Ok((parsed, _)) = mailparse::parse_headers(&msg.raw) {
            for h in parsed {
                headers.push(json!({"name": h.get_key(), "value": h.get_value()}));
            }
        }
        base["payload"] = json!({"headers": headers});
    }
    base
}
