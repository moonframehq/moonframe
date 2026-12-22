//! qBittorrent's Web API, served by Riptide's own engine, so Sonarr,
//! Radarr, Prowlarr, autobrr and cross-seed talk to Riptide as they talk to
//! qBittorrent. It listens on loopback only (`api_port` in provider.toml) and
//! needs a sign-in with `api_password`, of at least 16 characters; it does
//! not start without one.
//!
//! A web page in a browser can reach a loopback port too, so a request whose
//! `Host` is not this loopback address and port is refused (DNS rebinding),
//! as is one whose `Origin` or `Referer` names another site (cross-site
//! requests). Session IDs are 256 random bits from the system, and the
//! password and IDs are compared in constant time. The API may change less
//! than the app: no network settings (the VPN guard owns them) and no save
//! paths (torrents go to their category's folder).
//!
//! Each request is handed to the provider's thread, which owns the engine,
//! and answered from there.

use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

/// The largest request read: a .torrent or a few.
const BODY: usize = 32 * 1024 * 1024;
/// The most bytes the request line and headers may take together.
const HEAD: u64 = 64 * 1024;
/// The most requests read at once; more are turned away.
const CONNECTIONS: usize = 16;
/// The shortest password the API starts with: five guesses every few
/// minutes get nowhere near one this long.
pub(crate) const PASSWORD_LENGTH: usize = 16;
/// How long the request line and headers may take to arrive, together:
/// one deadline, not one per read, so a sender dripping a byte at a time
/// cannot hold a connection.
const HEAD_TIME: Duration = Duration::from_secs(10);
/// How long the body may take to arrive.
const BODY_TIME: Duration = Duration::from_secs(60);
/// Failed sign-ins allowed before the API stops taking any for a while.
const GUESSES: u32 = 5;
/// How long sign-ins stay shut after too many failed: doubled each time,
/// up to 8 times as long (4 minutes). Every caller is on loopback, so the
/// count cannot be kept per address: a lockout shuts sign-ins for all,
/// but sessions already signed in (an *arr app's) go on working.
const LOCKOUT: Duration = Duration::from_secs(30);
/// How long a failed sign-in waits before its answer.
const FAILED_DELAY: Duration = Duration::from_secs(1);

/// One request, for the provider to answer.
pub(crate) struct Call {
    pub method: String,
    /// From `/api/v2/`, with its query.
    pub path: String,
    pub form: Vec<(String, String)>,
    /// `(field, file name, bytes)` of a multipart upload.
    pub files: Vec<(String, String, Vec<u8>)>,
    pub cookie: Option<String>,
    /// `Host`, and `Origin` or `Referer` when sent.
    pub host: String,
    pub origin: Option<String>,
    pub reply: Sender<Answer>,
}

pub(crate) struct Answer {
    pub status: u16,
    pub body: Vec<u8>,
    pub json: bool,
    /// A session cookie to set (after a sign-in).
    pub cookie: Option<String>,
}

impl Answer {
    pub(crate) fn text(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            body: body.into().into_bytes(),
            json: false,
            cookie: None,
        }
    }
}

/// The listening socket's thread: it stops, and frees the port, when this
/// is dropped with the provider.
pub(crate) struct Server {
    pub calls: Receiver<Call>,
    pub port: u16,
    stop: Arc<AtomicBool>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the thread waiting in accept, so it sees the flag.
        let _ = TcpStream::connect_timeout(
            &SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.port).into(),
            Duration::from_secs(1),
        );
    }
}

/// One request being read: counts against [`CONNECTIONS`] until it goes.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Listen on `127.0.0.1:port` (0: any free port); calls come out of the
/// server's receiver.
pub(crate) fn serve(port: u16) -> Result<Server, String> {
    let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port))
        .map_err(|e| format!("cannot listen on port {port}: {e}"))?;
    let bound = listener.local_addr().map_err(|e| e.to_string())?.port();
    let (sender, receiver) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    let open = Arc::new(AtomicUsize::new(0));
    thread::Builder::new()
        .name("riptide-webapi".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                if stopped.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else {
                    continue;
                };
                if open.fetch_add(1, Ordering::SeqCst) >= CONNECTIONS {
                    open.fetch_sub(1, Ordering::SeqCst);
                    continue; // dropped: closed at once
                }
                let slot = Slot(Arc::clone(&open));
                let sender = sender.clone();
                let _ = thread::Builder::new()
                    .name("riptide-webapi-call".to_owned())
                    .spawn(move || {
                        handle(stream, &sender, bound);
                        drop(slot);
                    });
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(Server {
        calls: receiver,
        port: bound,
        stop,
    })
}

fn handle(stream: TcpStream, calls: &Sender<Call>, port: u16) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut writer = match stream.try_clone() {
        Ok(writer) => writer,
        Err(_) => return,
    };
    let answer = match read(stream, port) {
        Ok(Some((call, reply))) => {
            if calls.send(call).is_err() {
                Answer::text(503, "Riptide is stopping")
            } else {
                reply
                    .recv_timeout(Duration::from_secs(30))
                    .unwrap_or_else(|_| Answer::text(504, "Riptide did not answer"))
            }
        },
        Ok(None) => return,
        Err(refusal) => refusal,
    };
    // A wrong password costs time, on this connection's thread.
    if answer.body == b"Fails." {
        thread::sleep(FAILED_DELAY);
    }
    let reason = match answer.status {
        200 => "OK",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        405 => "Method Not Allowed",
        404 => "Not Found",
        409 => "Conflict",
        415 => "Unsupported Media Type",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Length: {}\r\nContent-Type: {}\r\nConnection: close\r\n",
        answer.status,
        answer.body.len(),
        if answer.json {
            "application/json"
        } else {
            "text/plain; charset=UTF-8"
        }
    );
    if let Some(cookie) = answer.cookie {
        head.push_str(&format!(
            "Set-Cookie: SID={cookie}; HttpOnly; SameSite=Strict; path=/\r\n"
        ));
    }
    head.push_str("\r\n");
    let _ = writer.write_all(head.as_bytes());
    let _ = writer.write_all(&answer.body);
}

type Request = (Call, Receiver<Answer>);

/// Read one line of the head, from what is left of [`HEAD`].
fn head_line(reader: &mut impl BufRead, left: &mut u64) -> Result<String, String> {
    let mut line = String::new();
    let read = reader
        .take(*left)
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    *left -= read as u64;
    if *left == 0 && !line.ends_with('\n') {
        return Err("the request's head is too large".to_owned());
    }
    Ok(line)
}

fn read(stream: TcpStream, port: u16) -> Result<Option<Request>, Answer> {
    read_checked(stream, port).map_err(|problem| match problem {
        Refusal::Forbidden(why) => Answer::text(403, why),
        Refusal::Bad(problem) => Answer::text(400, problem),
    })
}

/// Why a request was not read through.
enum Refusal {
    // keep-sorted start
    Bad(String),
    Forbidden(&'static str),
    // keep-sorted end
}

impl From<String> for Refusal {
    fn from(problem: String) -> Self {
        Self::Bad(problem)
    }
}

impl From<&str> for Refusal {
    fn from(problem: &str) -> Self {
        Self::Bad(problem.to_owned())
    }
}

/// A stream every read of which must end by one deadline.
struct Deadline {
    stream: TcpStream,
    by: Instant,
}

impl Read for Deadline {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let left = self.by.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buffer)
    }
}

fn read_checked(stream: TcpStream, port: u16) -> Result<Option<Request>, Refusal> {
    let mut reader = BufReader::new(Deadline {
        stream,
        by: Instant::now() + HEAD_TIME,
    });
    let mut left = HEAD;
    let line = head_line(&mut reader, &mut left)?;
    if line.is_empty() {
        return Ok(None);
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let target = parts.next().unwrap_or("").to_owned();
    let mut length = 0usize;
    let mut content_type = String::new();
    let mut cookie = None;
    let mut host = String::new();
    let mut origin = None;
    loop {
        let header = head_line(&mut reader, &mut left)?;
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        let Some((name, value)) = header.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.parse().map_err(|_| "a bad Content-Length")?,
            "content-type" => content_type = value.to_owned(),
            "host" => host = value.to_ascii_lowercase(),
            "origin" | "referer" => {
                // The scheme and authority, without the path.
                let site = value.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
                origin = Some(site.to_ascii_lowercase());
            },
            "cookie" => {
                cookie = value
                    .split(';')
                    .filter_map(|pair| pair.trim().split_once('='))
                    .find(|(key, _)| *key == "SID" || key.starts_with("QBT_SID"))
                    .map(|(_, sid)| sid.to_owned());
            },
            _ => {},
        }
    }
    if let Some(why) = refused(port, &host, origin.as_deref()) {
        return Err(Refusal::Forbidden(why));
    }
    if length > BODY {
        return Err("too large".into());
    }
    // Read what comes rather than trust the length given up front.
    reader.get_mut().by = Instant::now() + BODY_TIME;
    let mut body = Vec::new();
    reader
        .take(length as u64)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    if body.len() != length {
        return Err("the body ended early".into());
    }
    let Some(path) = target.strip_prefix("/api/v2/") else {
        return Err("Riptide serves only /api/v2/".into());
    };
    let (form, files) = if content_type.starts_with("multipart/form-data") {
        let boundary = content_type
            .split(';')
            .find_map(|part| part.trim().strip_prefix("boundary="))
            .map(|b| b.trim_matches('"').to_owned())
            .ok_or("a multipart body with no boundary")?;
        // RFC 2046 caps a boundary at 70 characters; a longer one would
        // only make the search for it costly.
        if boundary.is_empty() || boundary.len() > 70 {
            return Err("a multipart boundary of 1 to 70 characters".into());
        }
        multipart(&body, &boundary)
    } else {
        (urlencoded(&String::from_utf8_lossy(&body)), Vec::new())
    };
    let (reply, answer) = mpsc::channel();
    Ok(Some((
        Call {
            method,
            path: path.to_owned(),
            form,
            files,
            cookie,
            host,
            origin,
            reply,
        },
        answer,
    )))
}

/// `a=1&b=x%20y`, as pairs.
pub(crate) fn urlencoded(text: &str) -> Vec<(String, String)> {
    text.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            (decode(key), decode(value))
        })
        .collect()
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => match (
                bytes.get(i + 1).and_then(hex),
                bytes.get(i + 2).and_then(hex),
            ) {
                (Some(high), Some(low)) => {
                    out.push(high << 4 | low);
                    i += 2;
                },
                _ => out.push(b'%'),
            },
            byte => out.push(byte),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A hex digit's value.
fn hex(digit: &u8) -> Option<u8> {
    char::from(*digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}

/// A multipart body's fields and files.
pub(crate) fn multipart(
    body: &[u8],
    boundary: &str,
) -> (Vec<(String, String)>, Vec<(String, String, Vec<u8>)>) {
    let delimiter = format!("--{boundary}").into_bytes();
    let mut form = Vec::new();
    let mut files = Vec::new();
    let mut rest = body;
    while let Some(start) = find(rest, &delimiter) {
        rest = &rest[start + delimiter.len()..];
        if rest.starts_with(b"--") {
            break;
        }
        let rest_part = rest.strip_prefix(b"\r\n").unwrap_or(rest);
        let Some(end) = find(rest_part, &delimiter) else {
            break;
        };
        let part = &rest_part[..end];
        let part = part.strip_suffix(b"\r\n").unwrap_or(part);
        if let Some(split) = find(part, b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&part[..split]);
            let content = &part[split + 4..];
            let disposition = headers
                .lines()
                .find(|line| line.to_ascii_lowercase().starts_with("content-disposition"))
                .unwrap_or("");
            let attribute = |key: &str| {
                disposition
                    .split(';')
                    .filter_map(|piece| piece.trim().strip_prefix(&format!("{key}=")))
                    .map(|value| value.trim_matches('"').to_owned())
                    .next()
            };
            let name = attribute("name").unwrap_or_default();
            match attribute("filename") {
                Some(file) => files.push((name, file, content.to_vec())),
                None => form.push((name, String::from_utf8_lossy(content).into_owned())),
            }
        }
        rest = &rest_part[end..];
    }
    (form, files)
}

/// Where `needle` first is in `haystack`, in linear time.
fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    memchr::memmem::find(haystack, needle)
}

/// Signed-in sessions and the password that opens one.
pub(crate) struct Gate {
    password: String,
    /// The port served, to know this server's own `Host`.
    port: u16,
    sessions: Vec<String>,
    /// Failed sign-ins since the last that worked or the last lockout.
    failures: u32,
    lockouts: u32,
    shut_until: Option<Instant>,
}

impl Gate {
    pub(crate) fn new(password: String, port: u16) -> Self {
        Self {
            password,
            port,
            sessions: Vec::new(),
            failures: 0,
            lockouts: 0,
            shut_until: None,
        }
    }

    /// Note a failed sign-in; enough of them shut sign-ins for a while,
    /// longer each time.
    fn failed(&mut self) {
        self.failures += 1;
        if self.failures >= GUESSES {
            self.failures = 0;
            let factor = 1u32 << self.lockouts.min(3);
            self.lockouts += 1;
            self.shut_until = Some(Instant::now() + LOCKOUT * factor);
        }
    }
}

/// Whether `host` is this server: loopback at `port`.
fn ours(port: u16, host: &str) -> bool {
    [
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!("[::1]:{port}"),
    ]
    .iter()
    .any(|ours| ours == host)
}

/// Why a request's head alone refuses it: another name for this server
/// (DNS rebinding), or another site's page. Checked before the body is
/// read, so a page cannot make the app read and copy large bodies.
fn refused(port: u16, host: &str, origin: Option<&str>) -> Option<&'static str> {
    if !ours(port, host) {
        return Some("Forbidden: not this server's address");
    }
    if let Some(origin) = origin
        && !origin
            .strip_prefix("http://")
            .is_some_and(|host| ours(port, host))
    {
        return Some("Forbidden: another site");
    }
    None
}

/// `a == b` without returning early at the first difference.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// 256 random bits from the system, as hex.
fn session_id() -> Option<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).ok()?;
    Some(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Fields the API may not set: where files go (torrents go to their
/// category's folder).
const FORBIDDEN_FIELDS: &[&str] = &[
    "savepath",
    "savePath",
    "save_path",
    "downloadPath",
    "download_path",
];

/// Answer one call with the engine: qBittorrent's own replies, 403 until
/// signed in, and 403 to other sites and other names for this server.
/// While the VPN guard `holds` torrents stopped, what is added stays
/// stopped and nothing starts.
pub(crate) fn answer(
    client: &mut crate::qbit::Client,
    gate: &mut Gate,
    call: &Call,
    holds: bool,
) -> Answer {
    use crate::qbit::Failure;
    if let Some(why) = refused(gate.port, &call.host, call.origin.as_deref()) {
        return Answer::text(403, why);
    }
    let route = call.path.split('?').next().unwrap_or("");
    if route == "auth/login" {
        // Only a POST signs in, as in qBittorrent: a browser sends `Origin`
        // with every cross-site POST, so a web page's is refused above,
        // whereas a plain cross-site GET may come with neither `Origin` nor
        // `Referer` and must not count as a wrong guess.
        if call.method != "POST" {
            return Answer::text(405, "Sign in with a POST");
        }
        if gate.shut_until.is_some_and(|until| Instant::now() < until) {
            return Answer::text(403, "Too many failed sign-ins: wait, then try again");
        }
        let given = call
            .form
            .iter()
            .find(|(k, _)| k == "password")
            .map_or("", |(_, v)| v.as_str());
        if !same(&gate.password, given) {
            gate.failed();
            return Answer::text(200, "Fails.");
        }
        gate.failures = 0;
        gate.lockouts = 0;
        let Some(sid) = session_id() else {
            return Answer::text(500, "no randomness");
        };
        gate.sessions.push(sid.clone());
        let excess = gate.sessions.len().saturating_sub(64);
        gate.sessions.drain(..excess);
        return Answer {
            status: 200,
            body: b"Ok.".to_vec(),
            json: false,
            cookie: Some(sid),
        };
    }
    let signed_in = call
        .cookie
        .as_ref()
        .is_some_and(|sid| gate.sessions.iter().any(|ours| same(ours, sid)));
    if !signed_in {
        return Answer::text(403, "Forbidden");
    }
    // Network settings are the VPN guard's and the user's.
    if route.starts_with("rss/")
        || matches!(
            route,
            "app/setPreferences"
                | "torrents/editCategory"
                | "torrents/setLocation"
                | "torrents/renameFile"
                | "torrents/renameFolder"
                | "torrents/rename"
                | "transfer/banPeers"
        )
    {
        return Answer::text(403, "Riptide's settings are changed in Riptide");
    }
    if holds
        && matches!(
            route,
            "torrents/start"
                | "torrents/resume"
                | "torrents/recheck"
                | "torrents/reannounce"
                | "torrents/setForceStart"
        )
    {
        return Answer::text(409, "The VPN is down: Riptide keeps torrents stopped");
    }
    let mut form: Vec<(&str, &str)> = call
        .form
        .iter()
        .filter(|(k, _)| !FORBIDDEN_FIELDS.contains(&k.as_str()))
        .filter(|(k, _)| !(holds && matches!(k.as_str(), "stopped" | "paused" | "stopCondition")))
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    if holds && route == "torrents/add" {
        if form.iter().any(|(key, value)| {
            *key == "urls"
                && value.lines().map(str::trim).any(|line| {
                    !line.is_empty() && !line.to_ascii_lowercase().starts_with("magnet:")
                })
        }) {
            return Answer::text(409, "URL downloads must wait for the VPN");
        }
        form.extend([("stopped", "true"), ("paused", "true")]);
    }
    let result = if call.method == "POST" && route == "torrents/add" {
        let files: Vec<(&str, &str, &[u8])> = call
            .files
            .iter()
            .map(|(n, f, b)| (n.as_str(), f.as_str(), b.as_slice()))
            .collect();
        client
            .post_multipart(route, &form, &files)
            .map(|text| (text, false))
    } else if call.method == "POST" {
        client.post_form(route, &form).map(|text| (text, false))
    } else if matches!(route, "app/version" | "app/webapiVersion") {
        client.get_text(route).map(|text| (text, false))
    } else {
        client
            .get_json(&call.path)
            .map(|value| (value.to_string(), true))
    };
    match result {
        Ok((body, json)) => Answer {
            status: 200,
            body: body.into_bytes(),
            json,
            cookie: None,
        },
        Err(Failure::Status(status)) => Answer::text(status, "Not Found"),
        Err(Failure::Refused(status, reason)) => Answer::text(status, reason),
        Err(failure) => Answer::text(400, failure.to_string()),
    }
}

impl crate::Provider {
    /// Serve qBittorrent's Web API on `api_port` (or `RIPTIDE_API_PORT`),
    /// loopback only, with `api_password` (or `RIPTIDE_API_PASSWORD`).
    pub(crate) fn serve_api(&mut self, settings: &serde_json::Value) {
        let port = std::env::var("RIPTIDE_API_PORT")
            .ok()
            .and_then(|p| p.parse::<u16>().ok())
            .or_else(|| {
                settings
                    .get("api_port")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|p| u16::try_from(p).ok())
            });
        let Some(port) = port else {
            return;
        };
        let password = std::env::var("RIPTIDE_API_PASSWORD")
            .ok()
            .or_else(|| {
                settings
                    .get("api_password")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .filter(|p| !p.is_empty());
        // Any web page can reach a loopback port: never serve without one.
        let Some(password) = password else {
            self.notify(
                "error",
                "The Web API did not start".to_owned(),
                "Set RIPTIDE_API_PASSWORD (or api_password) first".to_owned(),
            );
            return;
        };
        // Sign-ins shut for minutes after a few wrong guesses, not hours (a
        // lockout shuts them for every app): only a long password makes
        // guessing hopeless at that pace.
        if password.chars().count() < PASSWORD_LENGTH {
            self.notify(
                "error",
                "The Web API did not start".to_owned(),
                format!(
                    "Its password must be at least {} characters",
                    PASSWORD_LENGTH
                ),
            );
            return;
        }
        match serve(port) {
            Ok(server) => {
                let port = server.port;
                self.web_api = Some((server, Gate::new(password, port)));
            },
            Err(problem) => self.notify("error", "The Web API did not start".to_owned(), problem),
        }
    }

    /// Answer what Sonarr, Radarr and the like asked since the last tick.
    pub(crate) fn answer_api(&mut self) {
        let holds = self.guard.as_ref().is_some_and(crate::vpn::Guard::holds);
        let (Some((server, gate)), Some(client)) = (&mut self.web_api, &mut self.client) else {
            return;
        };
        while let Ok(call) = server.calls.try_recv() {
            let answer = answer(client, gate, &call, holds);
            let _ = call.reply.send(answer);
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {
        crate::{
            qbit::{Account, Client},
            webapi::{Call, GUESSES, Gate, HEAD, answer, decode, head_line, refused, urlencoded},
        },
        std::{io::Cursor, sync::mpsc},
    };

    #[test]
    fn another_sites_request_is_refused_from_its_head() {
        assert_eq!(refused(8090, "127.0.0.1:8090", None), None);
        assert_eq!(
            refused(8090, "localhost:8090", Some("http://localhost:8090")),
            None
        );
        assert!(refused(8090, "127.0.0.1:8090", Some("https://evil.example")).is_some());
        assert!(
            refused(8090, "evil.example:8090", None).is_some(),
            "DNS rebinding"
        );
        assert!(refused(8090, "127.0.0.1:9999", None).is_some());
    }

    #[test]
    fn too_many_wrong_passwords_shut_sign_ins() {
        let mut gate = Gate::new("right".to_owned(), 8090);
        let mut client = Client::new(Account {
            url: "http://127.0.0.1:9".to_owned(),
            username: String::new(),
            password: String::new(),
        });
        let mut sign_in = |gate: &mut Gate, method: &str, password: &str| {
            let (reply, _answers) = mpsc::channel();
            let call = Call {
                method: method.to_owned(),
                path: "auth/login".to_owned(),
                form: vec![("password".to_owned(), password.to_owned())],
                files: Vec::new(),
                cookie: None,
                host: "127.0.0.1:8090".to_owned(),
                origin: None,
                reply,
            };
            let answer = answer(&mut client, gate, &call, false);
            (answer.status, String::from_utf8(answer.body).unwrap())
        };
        for _ in 0..GUESSES * 2 {
            assert_eq!(
                sign_in(&mut gate, "GET", "guess").0,
                405,
                "a GET is no guess"
            );
        }
        for _ in 0..GUESSES {
            assert_eq!(
                sign_in(&mut gate, "POST", "guess"),
                (200, "Fails.".to_owned())
            );
        }
        assert_eq!(
            sign_in(&mut gate, "POST", "right").0,
            403,
            "shut, even to the right one"
        );
        gate.shut_until = None;
        assert_eq!(sign_in(&mut gate, "POST", "right"), (200, "Ok.".to_owned()));
    }

    #[test]
    fn a_drip_fed_head_runs_out_of_time() {
        use {
            crate::webapi::Deadline,
            std::{
                io::{BufRead, BufReader, Write},
                net::{TcpListener, TcpStream},
                thread,
                time::{Duration, Instant},
            },
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let dripper = thread::spawn(move || {
            let mut stream = TcpStream::connect(address).unwrap();
            for _ in 0..30 {
                if stream.write_all(b"a").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        });
        let (stream, _) = listener.accept().unwrap();
        let started = Instant::now();
        let mut reader = BufReader::new(Deadline {
            stream,
            by: started + Duration::from_millis(300),
        });
        let mut line = String::new();
        assert!(reader.read_line(&mut line).is_err(), "{line}");
        assert!(started.elapsed() < Duration::from_millis(900));
        drop(reader);
        dripper.join().unwrap();
    }

    #[test]
    fn a_boundary_that_repeats_is_found_fast() {
        // Every offset nearly matches: a naive scan would compare the
        // whole delimiter at each.
        let boundary = "AB".repeat(35);
        let mut body = format!("--{boundary}").into_bytes();
        body.extend(b"AB".repeat(2_000_000));
        let started = std::time::Instant::now();
        let (form, files) = crate::webapi::multipart(&body, &boundary);
        assert!(form.is_empty() && files.is_empty());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }

    #[test]
    fn decode_takes_bytes_not_characters() {
        assert_eq!(decode("a%20b+c"), "a b c");
        assert_eq!(decode("caf%C3%A9"), "café");
        // A `%` before a character of several bytes, or at the end, stays.
        assert_eq!(decode("%éé"), "%éé");
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%4"), "%4");
        assert_eq!(urlencoded("tags=%E2%9C%93&x="), vec![
            ("tags".to_owned(), "✓".to_owned()),
            ("x".to_owned(), String::new()),
        ]);
    }

    #[test]
    fn the_head_is_capped() {
        let mut left = HEAD;
        let mut fine = Cursor::new(b"GET / HTTP/1.1\r\nHost: x\r\n\r\n".to_vec());
        assert_eq!(
            head_line(&mut fine, &mut left).unwrap(),
            "GET / HTTP/1.1\r\n"
        );
        let endless = vec![b'a'; usize::try_from(HEAD).unwrap() * 2];
        let mut left = HEAD;
        assert!(head_line(&mut Cursor::new(endless), &mut left).is_err());
    }
}
