//! Offline, stateful fake Microsoft Graph HTTP server for conformance tests.
#[path = "fake_handlers.rs"]
mod fake_handlers;

use {
    fake_handlers::{dispatch, write_response},
    std::{
        collections::HashMap,
        io::{BufRead, BufReader, Read},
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
    pub attachments: Vec<(String, String, Vec<u8>)>,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) folders: Vec<FakeFolder>,
    pub(super) messages: HashMap<String, FakeMessage>,
    /// Per-message Graph `changeKey` values (`id -> changeKey`).
    pub(super) change_keys: HashMap<String, String>,
    /// Per-folder delta queue: `(folder_id -> (upserted_ids, removed_ids))`.
    pub(super) pending_delta: HashMap<String, (Vec<String>, Vec<String>)>,
    /// Issued delta tokens `(token -> folder_id)`.
    pub(super) valid_tokens: HashMap<String, String>,
    pub(super) token_seq: usize,
    pub(super) id_seq: usize,
    pub(super) sent_mimes: Vec<Vec<u8>>,
    pub(super) page_size: usize,
    pub(super) value_delay: Duration,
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
    reject_next_draft: Arc<AtomicBool>,
    drop_after_draft_create: Arc<AtomicBool>,
    fail_next_get_message: Arc<AtomicBool>,
    drop_after_delete: Arc<AtomicBool>,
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
        let reject_next_draft = Arc::new(AtomicBool::new(false));
        let drop_after_draft_create = Arc::new(AtomicBool::new(false));
        let fail_next_get_message = Arc::new(AtomicBool::new(false));
        let drop_after_delete = Arc::new(AtomicBool::new(false));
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
            reject_next_draft: Arc::clone(&reject_next_draft),
            drop_after_draft_create: Arc::clone(&drop_after_draft_create),
            fail_next_get_message: Arc::clone(&fail_next_get_message),
            drop_after_delete: Arc::clone(&drop_after_delete),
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
            reject_next_draft,
            drop_after_draft_create,
            fail_next_get_message,
            drop_after_delete,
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
            s.id_seq += 1;
            let ck = format!("ck-{}", s.id_seq);
            s.change_keys.insert(id.clone(), ck);
            s.messages.insert(id.clone(), msg);
            s.pending_delta.entry(folder).or_default().0.push(id);
        }
    }

    pub fn edit_draft_server_side(&self, id: &str, raw_mime: Vec<u8>) {
        if let Ok(mut s) = self.state.lock()
            && let Some(folder_id) = s.messages.get_mut(id).map(|m| {
                m.raw_mime = raw_mime;
                m.folder_id.clone()
            })
        {
            s.id_seq += 1;
            let ck = format!("ck-{}", s.id_seq);
            s.change_keys.insert(id.to_owned(), ck);
            s.pending_delta
                .entry(folder_id)
                .or_default()
                .0
                .push(id.to_owned());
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

    pub fn messages_in_folder(&self, folder_id: &str) -> Vec<FakeMessage> {
        self.state
            .lock()
            .map(|s| {
                s.messages
                    .values()
                    .filter(|m| m.folder_id == folder_id)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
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

    pub fn reject_next_draft_create(&self) {
        self.reject_next_draft.store(true, Ordering::Release);
    }

    pub fn drop_after_next_draft_create(&self) {
        self.drop_after_draft_create.store(true, Ordering::Release);
    }

    pub fn fail_next_get_message(&self) {
        self.fail_next_get_message.store(true, Ordering::Release);
    }

    pub fn drop_after_next_delete(&self) {
        self.drop_after_delete.store(true, Ordering::Release);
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
pub(super) struct ServerContext {
    pub(super) base_url: String,
    expected_auth: String,
    pub(super) state: Arc<Mutex<State>>,
    mutating_requests: Arc<AtomicUsize>,
    pub(super) value_fetches: Arc<AtomicUsize>,
    in_flight: Arc<AtomicUsize>,
    max_in_flight: Arc<AtomicUsize>,
    pub(super) expire_410: Arc<AtomicBool>,
    pub(super) expire_sync_state: Arc<AtomicBool>,
    throttle_remaining: Arc<AtomicUsize>,
    throttle_status: Arc<AtomicUsize>,
    throttle_retry_after: Arc<AtomicUsize>,
    forbid_all: Arc<AtomicBool>,
    pub(super) reject_next_draft: Arc<AtomicBool>,
    pub(super) drop_after_draft_create: Arc<AtomicBool>,
    pub(super) fail_next_get_message: Arc<AtomicBool>,
    pub(super) drop_after_delete: Arc<AtomicBool>,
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
