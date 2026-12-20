//! Offline fake-server conformance suite for Microsoft Graph Calendar:
//! `/me/calendars`, `/me/calendars/{id}/calendarView/delta`, Windows-to-IANA
//! timezone mapping, event create/update/delete/RSVP behind `&WriteAccess`,
//! 410/`syncStateNotFound`, 429 `Retry-After`, `AdminConsent`, and read-only guard.
use {
    chrono::Utc,
    moonmail_calendar::{
        Calendar, CalendarApi, Error, EventPatch, Graph, Invitation, Rsvp, Window, windows_to_iana,
    },
    moonmail_network::{Account, BlockedReason, Service, WriteAccess},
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

const USER: &str = "alex@contoso.test";
type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Default)]
struct CalState {
    events: HashMap<String, Value>,
    pending_delta: Vec<Value>,
    rsvps: Vec<(String, String, bool)>,
    id_seq: usize,
}

struct FakeCalServer {
    base_url: String,
    state: Arc<Mutex<CalState>>,
    mutating_requests: Arc<AtomicUsize>,
    expire_next: Arc<AtomicBool>,
    throttle_remaining: Arc<AtomicUsize>,
    forbid_all: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl FakeCalServer {
    fn start(token: &str) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let base_url = format!("http://{}/v1.0/", listener.local_addr()?);
        let state = Arc::new(Mutex::new(CalState::default()));
        let mutating_requests = Arc::new(AtomicUsize::new(0));
        let expire_next = Arc::new(AtomicBool::new(false));
        let throttle_remaining = Arc::new(AtomicUsize::new(0));
        let forbid_all = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));

        let s = Arc::clone(&state);
        let m = Arc::clone(&mutating_requests);
        let exp = Arc::clone(&expire_next);
        let thr = Arc::clone(&throttle_remaining);
        let frb = Arc::clone(&forbid_all);
        let stp = Arc::clone(&stop);
        let expected_auth = format!("Bearer {token}");
        let base = base_url.clone();

        let handle = thread::spawn(move || {
            while !stp.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let s = Arc::clone(&s);
                        let m = Arc::clone(&m);
                        let exp = Arc::clone(&exp);
                        let thr = Arc::clone(&thr);
                        let frb = Arc::clone(&frb);
                        let auth = expected_auth.clone();
                        let base = base.clone();
                        thread::spawn(move || {
                            serve(stream, &base, &auth, &s, &m, &exp, &thr, &frb)
                        });
                    },
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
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
            expire_next,
            throttle_remaining,
            forbid_all,
            stop,
            handle: Some(handle),
        })
    }

    fn mutating_requests(&self) -> usize {
        self.mutating_requests.load(Ordering::Acquire)
    }

    fn insert_event(&self, id: &str, event: Value) {
        if let Ok(mut s) = self.state.lock() {
            s.events.insert(id.to_owned(), event);
        }
    }

    fn push_delta(&self, item: Value) {
        if let Ok(mut s) = self.state.lock() {
            s.pending_delta.push(item);
        }
    }

    fn rsvps(&self) -> Vec<(String, String, bool)> {
        self.state
            .lock()
            .map(|s| s.rsvps.clone())
            .unwrap_or_default()
    }
}

impl Drop for FakeCalServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn serve(
    mut stream: TcpStream,
    base_url: &str,
    expected_auth: &str,
    state: &Arc<Mutex<CalState>>,
    mutating: &Arc<AtomicUsize>,
    expire_next: &Arc<AtomicBool>,
    throttle_remaining: &Arc<AtomicUsize>,
    forbid_all: &Arc<AtomicBool>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("").to_owned();
    let mut len = 0usize;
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
                len = val.parse().unwrap_or(0);
            }
            headers.insert(key, val);
        }
    }
    let mut body = vec![0u8; len];
    if len > 0 && reader.read_exact(&mut body).is_err() {
        return;
    }
    if matches!(method.as_str(), "POST" | "PATCH" | "DELETE" | "PUT") {
        mutating.fetch_add(1, Ordering::AcqRel);
    }
    if headers.get("authorization").map(String::as_str) != Some(expected_auth) {
        send(&mut stream, 401, &[], b"{}");
        return;
    }
    if forbid_all.load(Ordering::Acquire) {
        send(
            &mut stream,
            403,
            &[],
            br#"{"error":{"code":"ErrorAccessDenied"}}"#,
        );
        return;
    }
    if throttle_remaining
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
        .is_ok()
    {
        send(
            &mut stream,
            429,
            &[("Retry-After", "0")],
            br#"{"error":{"code":"ApplicationThrottled"}}"#,
        );
        return;
    }

    let (path, query) = target.split_once('?').unwrap_or((&target, ""));
    let path = path.strip_prefix("/v1.0").unwrap_or(path);

    // GET /me/calendars (with pagination)
    if method == "GET" && path == "/me/calendars" {
        let resp = if query.contains("page=2") {
            json!({ "value": [{ "id": "cal-team", "name": "Team" }] })
        } else {
            json!({
                "value": [{ "id": "cal-primary", "name": "Calendar" }],
                "@odata.nextLink": format!("{base_url}me/calendars?page=2"),
            })
        };
        send_json(&mut stream, 200, &resp);
        return;
    }

    // GET /me/calendars/{id}/calendarView/delta
    if method == "GET"
        && path.starts_with("/me/calendars/")
        && path.ends_with("/calendarView/delta")
    {
        if query.contains("$deltatoken=") && expire_next.swap(false, Ordering::AcqRel) {
            send(
                &mut stream,
                410,
                &[],
                br#"{"error":{"code":"syncStateNotFound"}}"#,
            );
            return;
        }
        let Ok(mut s) = state.lock() else { return };
        let items: Vec<Value> = if query.contains("$deltatoken=") {
            std::mem::take(&mut s.pending_delta)
        } else {
            s.events.values().cloned().collect()
        };
        let delta_link =
            format!("{base_url}me/calendars/cal-primary/calendarView/delta?$deltatoken=tok-2");
        send_json(
            &mut stream,
            200,
            &json!({ "value": items, "@odata.deltaLink": delta_link }),
        );
        return;
    }

    // POST /me/calendars/{id}/events (create)
    if method == "POST" && path.starts_with("/me/calendars/") && path.ends_with("/events") {
        let Ok(mut payload) = serde_json::from_slice::<Value>(&body) else {
            send(&mut stream, 400, &[], b"{}");
            return;
        };
        let Ok(mut s) = state.lock() else { return };
        s.id_seq += 1;
        let id = format!("evt-{}", s.id_seq);
        payload["id"] = json!(id);
        payload["@odata.etag"] = json!("W/\"v1\"");
        s.events.insert(id, payload.clone());
        send_json(&mut stream, 201, &payload);
        return;
    }

    // POST /me/calendars/{id}/events/{eventId}/{accept|decline|tentativelyAccept}
    if method == "POST" && path.contains("/events/") {
        let segs: Vec<&str> = path.split('/').collect();
        if let (Some(&action), Some(&event_id)) =
            (segs.last(), segs.get(segs.len().saturating_sub(2)))
            && matches!(action, "accept" | "decline" | "tentativelyAccept")
        {
            let payload: Value = serde_json::from_slice(&body).unwrap_or_default();
            let notify = payload["sendResponse"].as_bool().unwrap_or(false);
            if let Ok(mut s) = state.lock() {
                s.rsvps
                    .push((event_id.to_owned(), action.to_owned(), notify));
            }
            send(&mut stream, 202, &[], b"");
            return;
        }
    }

    // PATCH /me/calendars/{id}/events/{eventId}
    if method == "PATCH" && path.contains("/events/") {
        let Some(event_id) = path.rsplit('/').next() else {
            send(&mut stream, 400, &[], b"{}");
            return;
        };
        let Ok(patch) = serde_json::from_slice::<Value>(&body) else {
            send(&mut stream, 400, &[], b"{}");
            return;
        };
        let Ok(mut s) = state.lock() else { return };
        if let Some(ev) = s.events.get_mut(event_id) {
            if let Some(obj) = patch.as_object()
                && let Some(target) = ev.as_object_mut()
            {
                for (k, v) in obj {
                    target.insert(k.clone(), v.clone());
                }
                target.insert("@odata.etag".into(), json!("W/\"v2\""));
            }
            let out = ev.clone();
            send_json(&mut stream, 200, &out);
        } else {
            send(&mut stream, 404, &[], b"{}");
        }
        return;
    }

    // DELETE /me/calendars/{id}/events/{eventId}
    if method == "DELETE" && path.contains("/events/") {
        let Some(event_id) = path.rsplit('/').next() else {
            send(&mut stream, 400, &[], b"{}");
            return;
        };
        let Ok(mut s) = state.lock() else { return };
        if s.events.remove(event_id).is_some() {
            send(&mut stream, 204, &[], b"");
        } else {
            send(&mut stream, 404, &[], b"{}");
        }
        return;
    }

    send(&mut stream, 404, &[], b"{}");
}

fn send_json(stream: &mut TcpStream, status: u16, value: &Value) {
    let bytes = value.to_string().into_bytes();
    send(
        stream,
        status,
        &[("Content-Type", "application/json")],
        &bytes,
    );
}

fn send(stream: &mut TcpStream, status: u16, headers: &[(&str, &str)], body: &[u8]) {
    let mut head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

fn write_access() -> moonmail_network::Result<WriteAccess> {
    Account::microsoft_graph(USER)?.write_access()
}

#[test]
fn graph_calendar_list_delta_windows_tz_expiry_and_throttle() -> TestResult {
    let server = FakeCalServer::start("cal-tok")?;
    server.insert_event(
        "evt-pacific",
        json!({
            "id": "evt-pacific",
            "@odata.etag": "W/\"e1\"",
            "subject": "Design Review",
            "start": { "dateTime": "2026-12-04T09:00:00.0000000", "timeZone": "Pacific Standard Time" },
            "end": { "dateTime": "2026-12-04T10:30:00.0000000", "timeZone": "Pacific Standard Time" },
            "isAllDay": false,
            "attendees": [
                { "emailAddress": { "address": USER }, "status": { "response": "notResponded" } },
                { "emailAddress": { "address": "bob@contoso.test" }, "status": { "response": "accepted" } }
            ]
        }),
    );

    let graph = Graph::with_base_url(&server.base_url, USER, "cal-tok".into())?
        .with_retry_policy(2, Duration::from_secs(2));

    // Paginated /me/calendars with injected 429 Retry-After: 0.
    server.throttle_remaining.store(1, Ordering::Release);
    let calendars = graph.calendars()?;
    assert_eq!(calendars.len(), 2);
    assert_eq!(calendars[0].id, "cal-primary");
    assert_eq!(calendars[1].id, "cal-team");

    // Initial calendarView/delta with Windows-to-IANA timezone conversion.
    let window = Window {
        start: "2026-12-01".parse()?,
        end: "2027-01-01".parse()?,
    };
    let page = graph.calendar_view_delta("cal-primary", &window, None)?;
    assert_eq!(page.events.len(), 1);
    let ev = &page.events[0];
    assert_eq!(ev.title, "Design Review");
    assert_eq!(ev.start, "2026-12-04 09:00:00 America/Los_Angeles");
    assert_eq!(
        windows_to_iana("Pacific Standard Time"),
        Some("America/Los_Angeles")
    );
    // 09:00 PST (UTC-8 in December) == 17:00 UTC.
    let (utc_start, utc_end) = ev.span_in(&Utc).ok_or("span_in failed")?;
    assert_eq!(utc_start.to_string(), "2026-12-04 17:00:00");
    assert_eq!(utc_end.to_string(), "2026-12-04 18:30:00");
    assert!(ev.pending);
    assert_eq!(ev.accepted_guests, vec!["bob@contoso.test"]);

    // Incremental delta carrying @removed.
    server.push_delta(json!({ "id": "evt-pacific", "@removed": { "reason": "deleted" } }));
    let inc = graph.calendar_view_delta("cal-primary", &window, Some(&page.delta_link))?;
    assert!(inc.events.is_empty());
    assert_eq!(inc.removed, vec!["evt-pacific"]);

    // 410 / syncStateNotFound maps cleanly to Error::CursorExpired.
    server.expire_next.store(true, Ordering::Release);
    let expired = graph.calendar_view_delta("cal-primary", &window, Some(&inc.delta_link));
    assert!(matches!(expired, Err(Error::CursorExpired)));

    // 403 maps cleanly to typed Blocked(AdminConsent) for Service::Calendar.
    server.forbid_all.store(true, Ordering::Release);
    let blocked = graph.calendars();
    assert!(matches!(
        blocked,
        Err(Error::Blocked(ref b))
            if b.service == Service::Calendar && b.reason == BlockedReason::AdminConsent
    ));
    assert_eq!(server.mutating_requests(), 0);
    Ok(())
}

#[cfg(not(feature = "read-only"))]
#[test]
fn graph_calendar_create_update_rsvp_delete_require_write_access() -> TestResult {
    let server = FakeCalServer::start("cal-write")?;
    let graph = Graph::with_base_url(&server.base_url, USER, "cal-write".into())?;
    let access = write_access()?;
    let cal = Calendar {
        id: "cal-primary".into(),
        name: "Calendar".into(),
    };
    let invite = Invitation::new(
        uuid::Uuid::new_v4(),
        "Roadmap Sync",
        "bob@contoso.test",
        "2026-12-10T15:00:00Z".parse()?,
        "2026-12-10T16:00:00Z".parse()?,
    )?;
    let created = graph.create_event(&access, &cal, &invite)?;
    assert_eq!(created.title, "Roadmap Sync");
    assert_eq!(created.etag, "W/\"v1\"");

    let updated = graph.update_event(
        &access,
        &cal,
        &created.id,
        &created.etag,
        &EventPatch {
            title: Some("Roadmap Sync (Updated)".into()),
            location: Some("Room 4B".into()),
            ..EventPatch::default()
        },
    )?;
    assert_eq!(updated.title, "Roadmap Sync (Updated)");
    assert_eq!(updated.etag, "W/\"v2\"");

    graph.rsvp(
        &access,
        &cal,
        &updated.id,
        Rsvp::Tentative,
        Some("Maybe"),
        true,
    )?;
    graph.rsvp(&access, &cal, &updated.id, Rsvp::Accept, None, true)?;
    graph.rsvp(&access, &cal, &updated.id, Rsvp::Decline, None, false)?;
    assert_eq!(
        server.rsvps(),
        vec![
            (updated.id.clone(), "tentativelyAccept".into(), true),
            (updated.id.clone(), "accept".into(), true),
            (updated.id.clone(), "decline".into(), false),
        ]
    );

    graph.delete_event(&access, &cal, &updated.id, &updated.etag)?;
    assert_eq!(server.mutating_requests(), 6);
    Ok(())
}

#[test]
fn read_only_account_cannot_obtain_calendar_write_access() -> TestResult {
    let mut account = Account::microsoft_graph(USER)?;
    account.read_only = true;
    assert!(account.write_access().is_err());
    Ok(())
}
