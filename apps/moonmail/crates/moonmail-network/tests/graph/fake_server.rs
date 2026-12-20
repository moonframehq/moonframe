//! Offline, stateful fake Microsoft Graph HTTP server for conformance tests.
use {
    base64::Engine,
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        io::{BufRead, BufReader, Read, Write},
        net::{TcpListener, TcpStream},
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, AtomicUsize, Ordering},
        },
        thread,
        time::Duration,
    },
};

#[derive(Clone)]
pub struct FakeFolder {
    pub id: String,
    pub display_name: String,
    pub parent_id: Option<String>,
    pub well_known: Option<String>,
}

#[derive(Clone)]
pub struct FakeMessage {
    pub id: String,
    pub folder_id: String,
    pub is_read: bool,
    pub flagged: bool,
    pub categories: Vec<String>,
    pub received_at: String,
    pub raw_mime: Vec<u8>,
    pub is_draft: bool,
    pub subject: String,
    pub body: String,
}

#[derive(Default)]
struct State {
    folders: Vec<FakeFolder>,
    messages: HashMap<String, FakeMessage>,
    /// Per-folder delta queue: `(token -> (upserted_ids, removed_ids))`.
    pending_delta: HashMap<String, (Vec<String>, Vec<String>)>,
    /// Issued delta tokens `(token -> folder_id)`.
    valid_tokens: HashMap<String, String>,
    token_seq: usize,
    id_seq: usize,
    sent_mimes: Vec<Vec<u8>>,
    page_size: usize,
    value_delay: Duration,
}

pub struct FakeGraphServer {
    base_url: String,
    state: Arc<Mutex<State>>,
    mutating_requests: Arc<AtomicUsize>,
    value_fetches: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
    expire_410: Arc<AtomicBool>,
    expire_sync_state: Arc<AtomicBool>,
    throttle_remaining: Arc<AtomicUsize>,
    throttle_status: Arc<AtomicUsize>,
    throttle_retry_after: Arc<AtomicUsize>,
    forbid_all: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl FakeGraphServer {
    pub fn start(token: &str) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let base_url = format!("http://{addr}/v1.0/");
        let state = Arc::new(Mutex::new(State {
            folders: vec![
                FakeFolder {
                    id: "fld-inbox".into(),
                    display_name: "Inbox".into(),
                    parent_id: None,
                    well_known: Some("inbox".into()),
                },
                FakeFolder {
                    id: "fld-drafts".into(),
                    display_name: "Drafts".into(),
                    parent_id: None,
                    well_known: Some("drafts".into()),
                },
                FakeFolder {
                    id: "fld-sent".into(),
                    display_name: "Sent Items".into(),
                    parent_id: None,
                    well_known: Some("sentitems".into()),
                },
                FakeFolder {
                    id: "fld-trash".into(),
                    display_name: "Deleted Items".into(),
                    parent_id: None,
                    well_known: Some("deleteditems".into()),
                },
                FakeFolder {
                    id: "fld-junk".into(),
                    display_name: "Junk Email".into(),
                    parent_id: None,
                    well_known: Some("junkemail".into()),
                },
                FakeFolder {
                    id: "fld-archive".into(),
                    display_name: "Archive".into(),
                    parent_id: None,
                    well_known: Some("archive".into()),
                },
            ],
            page_size: 50,
            ..State::default()
        }));
        let mutating_requests = Arc::new(AtomicUsize::new(0));
        let value_fetches = Arc::new(AtomicUsize::new(0));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let expire_410 = Arc::new(AtomicBool::new(false));
        let expire_sync_state = Arc::new(AtomicBool::new(false));
        let throttle_remaining = Arc::new(AtomicUsize::new(0));
        let throttle_status = Arc::new(AtomicUsize::new(429));
        let throttle_retry_after = Arc::new(AtomicUsize::new(0));
        let forbid_all = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));

        let ctx = ServerContext {
            base_url: base_url.clone(),
            expected_auth: format!("Bearer {token}"),
            state: Arc::clone(&state),
            mutating_requests: Arc::clone(&mutating_requests),
            value_fetches: Arc::clone(&value_fetches),
            in_flight: Arc::clone(&in_flight),
            max_in_flight: Arc::clone(&max_in_flight),
            expire_410: Arc::clone(&expire_410),
            expire_sync_state: Arc::clone(&expire_sync_state),
            throttle_remaining: Arc::clone(&throttle_remaining),
            throttle_status: Arc::clone(&throttle_status),
            throttle_retry_after: Arc::clone(&throttle_retry_after),
            forbid_all: Arc::clone(&forbid_all),
        };
        let stop_flag = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !stop_flag.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let ctx = ctx.clone();
                        thread::spawn(move || handle_connection(stream, &ctx));
                    },
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    },
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            base_url,
            state,
            mutating_requests,
            value_fetches,
            max_in_flight,
            expire_410,
            expire_sync_state,
            throttle_remaining,
            throttle_status,
            throttle_retry_after,
            forbid_all,
            stop,
            handle: Some(handle),
        })
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn mutating_requests(&self) -> usize {
        self.mutating_requests.load(Ordering::Acquire)
    }

    pub fn value_fetches(&self) -> usize {
        self.value_fetches.load(Ordering::Acquire)
    }

    pub fn max_in_flight(&self) -> usize {
        self.max_in_flight.load(Ordering::Acquire)
    }

    pub fn set_page_size(&self, page_size: usize) {
        if let Ok(mut s) = self.state.lock() {
            s.page_size = page_size.max(1);
        }
    }

    pub fn set_value_delay(&self, delay: Duration) {
        if let Ok(mut s) = self.state.lock() {
            s.value_delay = delay;
        }
    }

    pub fn add_folder(&self, folder: FakeFolder) {
        if let Ok(mut s) = self.state.lock() {
            s.folders.push(folder);
        }
    }

    pub fn rename_folder_server_side(&self, id: &str, new_name: &str) {
        if let Ok(mut s) = self.state.lock()
            && let Some(f) = s.folders.iter_mut().find(|f| f.id == id)
        {
            f.display_name = new_name.to_owned();
        }
    }

    pub fn add_message(&self, msg: FakeMessage) {
        if let Ok(mut s) = self.state.lock() {
            let folder = msg.folder_id.clone();
            let id = msg.id.clone();
            s.messages.insert(id.clone(), msg);
            s.pending_delta.entry(folder).or_default().0.push(id);
        }
    }

    pub fn move_message_server_side(&self, id: &str, dest_folder: &str) {
        if let Ok(mut s) = self.state.lock()
            && let Some(msg) = s.messages.get_mut(id)
        {
            let old_folder = std::mem::replace(&mut msg.folder_id, dest_folder.to_owned());
            s.pending_delta
                .entry(old_folder)
                .or_default()
                .1
                .push(id.to_owned());
            s.pending_delta
                .entry(dest_folder.to_owned())
                .or_default()
                .0
                .push(id.to_owned());
        }
    }

    pub fn remove_message_server_side(&self, id: &str) {
        if let Ok(mut s) = self.state.lock()
            && let Some(msg) = s.messages.remove(id)
        {
            s.pending_delta
                .entry(msg.folder_id)
                .or_default()
                .1
                .push(id.to_owned());
        }
    }

    pub fn message(&self, id: &str) -> Option<FakeMessage> {
        self.state.lock().ok()?.messages.get(id).cloned()
    }

    pub fn folders(&self) -> Vec<FakeFolder> {
        self.state
            .lock()
            .map(|s| s.folders.clone())
            .unwrap_or_default()
    }

    pub fn sent_mimes(&self) -> Vec<Vec<u8>> {
        self.state
            .lock()
            .map(|s| s.sent_mimes.clone())
            .unwrap_or_default()
    }

    pub fn expire_next_delta_with_410(&self) {
        self.expire_410.store(true, Ordering::Release);
    }

    pub fn expire_next_delta_with_sync_state_not_found(&self) {
        self.expire_sync_state.store(true, Ordering::Release);
    }

    pub fn throttle_next(&self, count: usize, status: u16, retry_after_secs: usize) {
        self.throttle_status
            .store(status as usize, Ordering::Release);
        self.throttle_retry_after
            .store(retry_after_secs, Ordering::Release);
        self.throttle_remaining.store(count, Ordering::Release);
    }

    pub fn set_forbid_all(&self, forbid: bool) {
        self.forbid_all.store(forbid, Ordering::Release);
    }
}

impl Drop for FakeGraphServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[derive(Clone)]
struct ServerContext {
    base_url: String,
    expected_auth: String,
    state: Arc<Mutex<State>>,
    mutating_requests: Arc<AtomicUsize>,
    value_fetches: Arc<AtomicUsize>,
    in_flight: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
    expire_410: Arc<AtomicBool>,
    expire_sync_state: Arc<AtomicBool>,
    throttle_remaining: Arc<AtomicUsize>,
    throttle_status: Arc<AtomicUsize>,
    throttle_retry_after: Arc<AtomicUsize>,
    forbid_all: Arc<AtomicBool>,
}

struct InFlightGuard<'a>(&'a AtomicUsize);
impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

fn handle_connection(mut stream: TcpStream, ctx: &ServerContext) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let current = ctx.in_flight.fetch_add(1, Ordering::AcqRel) + 1;
    let _guard = InFlightGuard(&ctx.in_flight);
    loop {
        let prev = ctx.max_in_flight.load(Ordering::Acquire);
        if current <= prev
            || ctx
                .max_in_flight
                .compare_exchange(prev, current, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            break;
        }
    }

    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("").to_owned();

    let mut content_length = 0usize;
    let mut headers = HashMap::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            if key == "content-length" {
                content_length = val.parse().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }
    let mut body = vec![0u8; content_length];
    if content_length > 0 && reader.read_exact(&mut body).is_err() {
        return;
    }

    if matches!(method.as_str(), "POST" | "PATCH" | "DELETE" | "PUT") {
        ctx.mutating_requests.fetch_add(1, Ordering::AcqRel);
    }

    if headers.get("authorization").map(String::as_str) != Some(ctx.expected_auth.as_str()) {
        write_response(
            &mut stream,
            401,
            &[],
            br#"{"error":{"code":"InvalidAuthenticationToken"}}"#,
        );
        return;
    }
    if ctx.forbid_all.load(Ordering::Acquire) {
        write_response(
            &mut stream,
            403,
            &[],
            br#"{"error":{"code":"ErrorAccessDenied","message":"Admin consent required"}}"#,
        );
        return;
    }
    let prefer = headers.get("prefer").map(String::as_str).unwrap_or("");
    if !prefer.contains("IdType=\"ImmutableId\"") {
        write_response(
            &mut stream,
            400,
            &[],
            br#"{"error":{"code":"MissingImmutableIdPrefer"}}"#,
        );
        return;
    }

    // Throttle injection.
    if ctx
        .throttle_remaining
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
        .is_ok()
    {
        let code = ctx.throttle_status.load(Ordering::Acquire) as u16;
        let retry = ctx.throttle_retry_after.load(Ordering::Acquire).to_string();
        write_response(
            &mut stream,
            code,
            &[("Retry-After", &retry)],
            br#"{"error":{"code":"ApplicationThrottled"}}"#,
        );
        return;
    }

    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let path = path.strip_prefix("/v1.0").unwrap_or(path);
    dispatch(&mut stream, ctx, &method, path, query, &body);
}

fn dispatch(
    stream: &mut TcpStream,
    ctx: &ServerContext,
    method: &str,
    path: &str,
    query: &str,
    body: &[u8],
) {
    // Raw MIME download: GET /me/messages/{id}/$value
    if method == "GET"
        && let Some(rest) = path.strip_prefix("/me/messages/")
        && let Some(id) = rest.strip_suffix("/$value")
    {
        ctx.value_fetches.fetch_add(1, Ordering::AcqRel);
        let (delay, raw) = {
            let Ok(s) = ctx.state.lock() else { return };
            (
                s.value_delay,
                s.messages.get(id).map(|m| m.raw_mime.clone()),
            )
        };
        if !delay.is_zero() {
            thread::sleep(delay);
        }
        match raw {
            Some(bytes) => {
                write_response(stream, 200, &[("Content-Type", "message/rfc822")], &bytes)
            },
            None => write_response(
                stream,
                404,
                &[],
                br#"{"error":{"code":"ErrorItemNotFound"}}"#,
            ),
        }
        return;
    }

    // Send mail: POST /me/sendMail
    if method == "POST" && path == "/me/sendMail" {
        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(body) else {
            write_response(stream, 400, &[], br#"{"error":{"code":"BadRequest"}}"#);
            return;
        };
        if let Ok(mut s) = ctx.state.lock() {
            s.sent_mimes.push(decoded);
        }
        write_response(stream, 202, &[], b"");
        return;
    }

    // Delta sync: GET /me/mailFolders/{id}/messages/delta
    if method == "GET"
        && let Some(rest) = path.strip_prefix("/me/mailFolders/")
        && let Some(folder_id) = rest.strip_suffix("/messages/delta")
    {
        handle_delta(stream, ctx, folder_id, query);
        return;
    }

    // Child folders: GET/POST /me/mailFolders/{id}/childFolders
    if let Some(rest) = path.strip_prefix("/me/mailFolders/")
        && let Some(parent_id) = rest.strip_suffix("/childFolders")
    {
        if method == "GET" {
            let Ok(s) = ctx.state.lock() else { return };
            let children: Vec<Value> = s
                .folders
                .iter()
                .filter(|f| f.parent_id.as_deref() == Some(parent_id))
                .map(|f| folder_json(&s, f))
                .collect();
            write_json(stream, 200, &json!({ "value": children }));
            return;
        }
        if method == "POST" {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                write_response(stream, 400, &[], b"{}");
                return;
            };
            let name = payload["displayName"].as_str().unwrap_or("").to_owned();
            let Ok(mut s) = ctx.state.lock() else { return };
            s.id_seq += 1;
            let id = format!("fld-custom-{}", s.id_seq);
            s.folders.push(FakeFolder {
                id: id.clone(),
                display_name: name,
                parent_id: Some(parent_id.to_owned()),
                well_known: None,
            });
            write_json(stream, 201, &json!({ "id": id }));
            return;
        }
    }

    // Root folders: GET/POST /me/mailFolders
    if path == "/me/mailFolders" {
        if method == "GET" {
            let Ok(s) = ctx.state.lock() else { return };
            let roots: Vec<Value> = s
                .folders
                .iter()
                .filter(|f| f.parent_id.is_none())
                .map(|f| folder_json(&s, f))
                .collect();
            write_json(stream, 200, &json!({ "value": roots }));
            return;
        }
        if method == "POST" {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                write_response(stream, 400, &[], b"{}");
                return;
            };
            let name = payload["displayName"].as_str().unwrap_or("").to_owned();
            let Ok(mut s) = ctx.state.lock() else { return };
            s.id_seq += 1;
            let id = format!("fld-custom-{}", s.id_seq);
            s.folders.push(FakeFolder {
                id: id.clone(),
                display_name: name,
                parent_id: None,
                well_known: None,
            });
            write_json(stream, 201, &json!({ "id": id }));
            return;
        }
    }

    // Single folder: GET/PATCH/DELETE /me/mailFolders/{id_or_wellknown}
    if let Some(id_or_wk) = path.strip_prefix("/me/mailFolders/")
        && !id_or_wk.contains('/')
    {
        if method == "GET" {
            let Ok(s) = ctx.state.lock() else { return };
            let found = s.folders.iter().find(|f| {
                f.id == id_or_wk
                    || f.well_known
                        .as_deref()
                        .is_some_and(|wk| wk.eq_ignore_ascii_case(id_or_wk))
            });
            match found {
                Some(f) => write_json(stream, 200, &folder_json(&s, f)),
                None => write_response(
                    stream,
                    404,
                    &[],
                    br#"{"error":{"code":"ErrorItemNotFound"}}"#,
                ),
            }
            return;
        }
        if method == "PATCH" {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                write_response(stream, 400, &[], b"{}");
                return;
            };
            let Ok(mut s) = ctx.state.lock() else { return };
            if let Some(f) = s.folders.iter_mut().find(|f| f.id == id_or_wk) {
                if let Some(name) = payload["displayName"].as_str() {
                    f.display_name = name.to_owned();
                }
                let cloned = f.clone();
                let out = folder_json(&s, &cloned);
                write_json(stream, 200, &out);
            } else {
                write_response(
                    stream,
                    404,
                    &[],
                    br#"{"error":{"code":"ErrorItemNotFound"}}"#,
                );
            }
            return;
        }
        if method == "DELETE" {
            let Ok(mut s) = ctx.state.lock() else { return };
            let before = s.folders.len();
            s.folders.retain(|f| f.id != id_or_wk);
            if s.folders.len() < before {
                write_response(stream, 204, &[], b"");
            } else {
                write_response(
                    stream,
                    404,
                    &[],
                    br#"{"error":{"code":"ErrorItemNotFound"}}"#,
                );
            }
            return;
        }
    }

    // Create draft: POST /me/messages
    if method == "POST" && path == "/me/messages" {
        let Ok(payload) = serde_json::from_slice::<Value>(body) else {
            write_response(stream, 400, &[], b"{}");
            return;
        };
        let Ok(mut s) = ctx.state.lock() else { return };
        s.id_seq += 1;
        let id = format!("imm-draft-{}", s.id_seq);
        let subject = payload["subject"].as_str().unwrap_or("").to_owned();
        let text = payload["body"]["content"].as_str().unwrap_or("").to_owned();
        let raw = format!(
            "From: me@contoso.test\r\nSubject: {subject}\r\nMessage-ID: <{id}@contoso.test>\r\n\r\n{text}\r\n"
        )
        .into_bytes();
        s.messages.insert(
            id.clone(),
            FakeMessage {
                id: id.clone(),
                folder_id: "fld-drafts".into(),
                is_read: true,
                flagged: false,
                categories: Vec::new(),
                received_at: "2026-12-01T12:00:00Z".into(),
                raw_mime: raw,
                is_draft: true,
                subject,
                body: text,
            },
        );
        s.pending_delta
            .entry("fld-drafts".into())
            .or_default()
            .0
            .push(id.clone());
        write_json(stream, 201, &json!({ "id": id }));
        return;
    }

    // Move or copy: POST /me/messages/{id}/move or /copy
    if method == "POST"
        && let Some(rest) = path.strip_prefix("/me/messages/")
        && let Some((id, action)) = rest.rsplit_once('/')
        && matches!(action, "move" | "copy")
    {
        let Ok(payload) = serde_json::from_slice::<Value>(body) else {
            write_response(stream, 400, &[], b"{}");
            return;
        };
        let Some(dest) = payload["destinationId"].as_str() else {
            write_response(stream, 400, &[], b"{}");
            return;
        };
        let Ok(mut s) = ctx.state.lock() else { return };
        if action == "move" {
            if let Some(msg) = s.messages.get_mut(id) {
                let old = std::mem::replace(&mut msg.folder_id, dest.to_owned());
                s.pending_delta
                    .entry(old)
                    .or_default()
                    .1
                    .push(id.to_owned());
                s.pending_delta
                    .entry(dest.to_owned())
                    .or_default()
                    .0
                    .push(id.to_owned());
                // With Prefer: IdType="ImmutableId", the ID stays identical across moves!
                write_json(stream, 201, &json!({ "id": id }));
            } else {
                write_response(
                    stream,
                    404,
                    &[],
                    br#"{"error":{"code":"ErrorItemNotFound"}}"#,
                );
            }
        } else if let Some(orig) = s.messages.get(id).cloned() {
            s.id_seq += 1;
            let new_id = format!("imm-copy-{}", s.id_seq);
            let mut copy = orig;
            copy.id = new_id.clone();
            copy.folder_id = dest.to_owned();
            s.messages.insert(new_id.clone(), copy);
            s.pending_delta
                .entry(dest.to_owned())
                .or_default()
                .0
                .push(new_id.clone());
            write_json(stream, 201, &json!({ "id": new_id }));
        } else {
            write_response(
                stream,
                404,
                &[],
                br#"{"error":{"code":"ErrorItemNotFound"}}"#,
            );
        }
        return;
    }

    // Single message: GET/PATCH/DELETE /me/messages/{id}
    if let Some(id) = path.strip_prefix("/me/messages/")
        && !id.contains('/')
    {
        if method == "GET" {
            let Ok(s) = ctx.state.lock() else { return };
            match s.messages.get(id) {
                Some(m) => write_json(stream, 200, &message_json(m)),
                None => write_response(
                    stream,
                    404,
                    &[],
                    br#"{"error":{"code":"ErrorItemNotFound"}}"#,
                ),
            }
            return;
        }
        if method == "PATCH" {
            let Ok(payload) = serde_json::from_slice::<Value>(body) else {
                write_response(stream, 400, &[], b"{}");
                return;
            };
            let Ok(mut s) = ctx.state.lock() else { return };
            if let Some(m) = s.messages.get_mut(id) {
                if let Some(read) = payload.get("isRead").and_then(Value::as_bool) {
                    m.is_read = read;
                }
                if let Some(status) = payload
                    .get("flag")
                    .and_then(|f| f.get("flagStatus"))
                    .and_then(Value::as_str)
                {
                    m.flagged = status.eq_ignore_ascii_case("flagged");
                }
                if let Some(cats) = payload.get("categories").and_then(Value::as_array) {
                    m.categories = cats
                        .iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect();
                }
                if let Some(subject) = payload.get("subject").and_then(Value::as_str) {
                    m.subject = subject.to_owned();
                }
                if let Some(content) = payload
                    .get("body")
                    .and_then(|b| b.get("content"))
                    .and_then(Value::as_str)
                {
                    m.body = content.to_owned();
                }
                let out = message_json(m);
                write_json(stream, 200, &out);
            } else {
                write_response(
                    stream,
                    404,
                    &[],
                    br#"{"error":{"code":"ErrorItemNotFound"}}"#,
                );
            }
            return;
        }
        if method == "DELETE" {
            let Ok(mut s) = ctx.state.lock() else { return };
            if let Some(msg) = s.messages.remove(id) {
                s.pending_delta
                    .entry(msg.folder_id)
                    .or_default()
                    .1
                    .push(id.to_owned());
                write_response(stream, 204, &[], b"");
            } else {
                write_response(
                    stream,
                    404,
                    &[],
                    br#"{"error":{"code":"ErrorItemNotFound"}}"#,
                );
            }
            return;
        }
    }

    write_response(stream, 404, &[], br#"{"error":{"code":"NotFound"}}"#);
}

fn handle_delta(stream: &mut TcpStream, ctx: &ServerContext, folder_id: &str, query: &str) {
    let params: HashMap<&str, &str> = query
        .split('&')
        .filter(|s| !s.is_empty())
        .filter_map(|kv| kv.split_once('='))
        .collect();
    let deltatoken = params.get("$deltatoken").copied();
    let skip: usize = params
        .get("$skip")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);

    if deltatoken.is_some() {
        if ctx.expire_410.swap(false, Ordering::AcqRel) {
            write_response(
                stream,
                410,
                &[],
                br#"{"error":{"code":"SyncStateNotFound","message":"Delta token expired"}}"#,
            );
            return;
        }
        if ctx.expire_sync_state.swap(false, Ordering::AcqRel) {
            write_response(
                stream,
                400,
                &[],
                br#"{"error":{"code":"syncStateNotFound","message":"Sync state not found"}}"#,
            );
            return;
        }
    }

    let Ok(mut s) = ctx.state.lock() else { return };
    if let Some(tok) = deltatoken {
        if s.valid_tokens.get(tok).map(String::as_str) != Some(folder_id) {
            write_response(
                stream,
                410,
                &[],
                br#"{"error":{"code":"syncStateNotFound"}}"#,
            );
            return;
        }
        let (upserts, removals) = s.pending_delta.remove(folder_id).unwrap_or_default();
        let mut items = Vec::new();
        for id in upserts {
            if let Some(m) = s.messages.get(&id)
                && m.folder_id == folder_id
            {
                items.push(message_json(m));
            }
        }
        for id in removals {
            items.push(json!({
                "id": id,
                "@removed": { "reason": "changed" },
            }));
        }
        s.token_seq += 1;
        let next_token = format!("dt-{}-{}", folder_id, s.token_seq);
        s.valid_tokens
            .insert(next_token.clone(), folder_id.to_owned());
        let delta_link = format!(
            "{}me/mailFolders/{folder_id}/messages/delta?$deltatoken={next_token}",
            ctx.base_url
        );
        write_json(
            stream,
            200,
            &json!({ "value": items, "@odata.deltaLink": delta_link }),
        );
        return;
    }

    // Initial / full sync with pagination.
    let mut folder_msgs: Vec<FakeMessage> = s
        .messages
        .values()
        .filter(|m| m.folder_id == folder_id)
        .cloned()
        .collect();
    folder_msgs.sort_by(|a, b| a.id.cmp(&b.id));
    let page_size = s.page_size;
    let slice = folder_msgs
        .get(skip..)
        .unwrap_or(&[])
        .iter()
        .take(page_size)
        .map(message_json)
        .collect::<Vec<_>>();
    let next_skip = skip + slice.len();
    if next_skip < folder_msgs.len() {
        let next_link = format!(
            "{}me/mailFolders/{folder_id}/messages/delta?$skip={next_skip}",
            ctx.base_url
        );
        write_json(
            stream,
            200,
            &json!({ "value": slice, "@odata.nextLink": next_link }),
        );
    } else {
        s.pending_delta.remove(folder_id);
        s.token_seq += 1;
        let next_token = format!("dt-{}-{}", folder_id, s.token_seq);
        s.valid_tokens
            .insert(next_token.clone(), folder_id.to_owned());
        let delta_link = format!(
            "{}me/mailFolders/{folder_id}/messages/delta?$deltatoken={next_token}",
            ctx.base_url
        );
        write_json(
            stream,
            200,
            &json!({ "value": slice, "@odata.deltaLink": delta_link }),
        );
    }
}

fn folder_json(s: &State, f: &FakeFolder) -> Value {
    let child_count = s
        .folders
        .iter()
        .filter(|c| c.parent_id.as_deref() == Some(f.id.as_str()))
        .count();
    json!({
        "id": f.id,
        "displayName": f.display_name,
        "childFolderCount": child_count,
        "wellKnownName": f.well_known,
    })
}

fn message_json(m: &FakeMessage) -> Value {
    json!({
        "id": m.id,
        "parentFolderId": m.folder_id,
        "isRead": m.is_read,
        "flag": { "flagStatus": if m.flagged { "flagged" } else { "notFlagged" } },
        "categories": m.categories,
        "receivedDateTime": m.received_at,
        "isDraft": m.is_draft,
    })
}

fn write_json(stream: &mut TcpStream, status: u16, value: &Value) {
    let bytes = value.to_string().into_bytes();
    write_response(
        stream,
        status,
        &[("Content-Type", "application/json")],
        &bytes,
    );
}

fn write_response(stream: &mut TcpStream, status: u16, headers: &[(&str, &str)], body: &[u8]) {
    let mut header = format!(
        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        header.push_str(&format!("{k}: {v}\r\n"));
    }
    header.push_str("\r\n");
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}
