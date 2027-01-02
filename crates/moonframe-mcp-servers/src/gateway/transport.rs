//! The dependency's public stdio helper caps responses at 256 KiB. Use
//! its Dispatcher with the gateway limit so screenshots and resources can
//! still cross. Read pings and cancellations even while a dialog is up.

use {
    herdr_mcp::{Dispatcher, Handler, MAX_GATEWAY_MESSAGE as LIMIT, ServerInfo},
    serde_json::{Value, json},
    std::{
        collections::HashMap,
        io::{self, BufRead, Read as _, Write},
        sync::{
            Arc, Mutex, PoisonError,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::{Duration, Instant},
    },
};

#[cfg(all(test, unix))]
mod tests;

type Pending = Mutex<HashMap<Value, Arc<AtomicBool>>>;

struct Request {
    id: Value,
    bytes: Vec<u8>,
    cancelled: Arc<AtomicBool>,
}

fn send(output: &Mutex<impl Write>, message: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(message)?;
    bytes.push(b'\n');
    let mut out = output.lock().unwrap_or_else(PoisonError::into_inner);
    out.write_all(&bytes)?;
    out.flush()
}

pub(super) fn serve(
    info: ServerInfo,
    input: impl BufRead + Send + 'static,
    output: impl Write + Send + 'static,
    mut handler: impl Handler,
) -> io::Result<()> {
    let output = Arc::new(Mutex::new(output));
    let pending = Arc::new(Pending::default());
    let (queue, requests) = mpsc::sync_channel(16);
    let reader = {
        let (output, pending) = (output.clone(), pending.clone());
        thread::Builder::new()
            .name("mcp-input".into())
            .spawn(move || read(input, &output, &pending, queue))?
    };
    let mut dispatcher = Dispatcher::with_limit(info, LIMIT);
    let mut revision = handler.tools_revision();
    let mut next = Instant::now() + Duration::from_secs(1);
    loop {
        if Instant::now() >= next {
            next = Instant::now() + Duration::from_secs(1);
            let current = handler.tools_revision();
            if dispatcher.initialized() && current != revision {
                revision = current;
                send(
                    &output,
                    &json!({"jsonrpc":"2.0", "method":"notifications/tools/list_changed"}),
                )?;
            }
        }
        let request = match requests.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(request) => request,
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        };
        handler.begin_request(request.cancelled.clone());
        let response = if request.cancelled.load(Ordering::Acquire) {
            None
        } else {
            dispatcher.handle_bytes(&request.bytes, &mut handler)
        };
        pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&request.id);
        handler.end_request();
        if let Some(response) = response
            && !request.cancelled.load(Ordering::Acquire)
        {
            send(&output, &response)?;
        }
    }
    reader
        .join()
        .map_err(|_| io::Error::other("MCP input thread stopped"))?
}

fn read(
    mut input: impl BufRead,
    output: &Mutex<impl Write>,
    pending: &Pending,
    queue: mpsc::SyncSender<Request>,
) -> io::Result<()> {
    let error = |id: &Value, code: i32, message: &str| {
        send(
            output,
            &json!({"jsonrpc":"2.0", "id":id, "error":{"code":code,"message":message}}),
        )
    };
    loop {
        let mut bytes = Vec::new();
        if input
            .by_ref()
            .take(LIMIT as u64 + 1)
            .read_until(b'\n', &mut bytes)?
            == 0
        {
            return Ok(());
        }
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
        } else if bytes.len() > LIMIT {
            input.skip_until(b'\n')?;
            error(&Value::Null, -32600, "Message exceeds the gateway limit")?;
            continue;
        }
        if bytes.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let envelope: Value = serde_json::from_slice(&bytes).unwrap_or_default();
        let id = &envelope["id"];
        let valid_id = id.is_i64() || id.as_str().is_some_and(|id| id.len() <= 128);
        if envelope["jsonrpc"] == "2.0" {
            if envelope["method"] == "notifications/cancelled" && envelope.get("id").is_none() {
                let waiting = pending.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(flag) = waiting.get(&envelope["params"]["requestId"]) {
                    flag.store(true, Ordering::Release);
                }
                continue;
            }
            if envelope["method"] == "ping"
                && valid_id
                && envelope.get("params").is_none_or(Value::is_object)
            {
                send(output, &json!({"jsonrpc":"2.0","id":id,"result":{}}))?;
                continue;
            }
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        if valid_id {
            let mut waiting = pending.lock().unwrap_or_else(PoisonError::into_inner);
            if waiting.contains_key(id) {
                drop(waiting);
                error(id, -32600, "Request ID already pending")?;
                continue;
            }
            waiting.insert(id.clone(), cancelled.clone());
        }
        let request = Request {
            id: id.clone(),
            bytes,
            cancelled,
        };
        match queue.try_send(request) {
            Ok(()) => {},
            Err(mpsc::TrySendError::Full(_)) if valid_id => {
                pending
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(id);
                error(id, -32000, "Too many pending requests")?;
            },
            Err(mpsc::TrySendError::Full(_)) => {},
            Err(mpsc::TrySendError::Disconnected(_)) => return Ok(()),
        }
    }
}
