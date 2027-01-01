//! Simple's optional Tailscale widget. Only the local daemon gets requests.
//! Unloading aborts even a request waiting on the daemon. The manifest uses
//! latest-only delivery so the host also discards queued updates from old runs.
use {
    crate::{
        Data, Handle, Native,
        tokio::{self, sync::mpsc},
    },
    moonframe_providers::Mods,
    reqwest::{Client, Response, StatusCode, redirect::Policy},
    serde_json::{Value, json},
    std::time::Duration,
};

#[cfg(target_os = "macos")]
const SOCKET: &str = "/var/run/tailscaled.socket";
#[cfg(not(target_os = "macos"))]
const SOCKET: &str = "/var/run/tailscale/tailscaled.sock";
const API: &str = "http://local-tailscaled.sock/localapi/v0";
const TIMEOUT: Duration = Duration::from_secs(5);
const UNAVAILABLE: &str = "Cannot reach tailscaled. Check that it is running.";
const DENIED: &str = "Permission denied. Check your Tailscale operator permissions.";
type ResultOf<T> = Result<T, &'static str>;

pub(super) fn native() -> Box<dyn Native> {
    Box::<Tailscale>::default()
}

#[derive(Default)]
struct Tailscale {
    writers: Mods,
    commands: Option<mpsc::Sender<Command>>,
    worker: Option<tokio::task::JoinHandle<()>>,
}

#[derive(Debug, PartialEq)]
enum Command {
    Retry,
    Set(bool),
}

impl Tailscale {
    fn start_watcher(&mut self, host: Handle, socket: String) {
        let (tx, rx) = mpsc::channel(1);
        self.worker = Some(crate::runtime().spawn(async move {
            serve(&socket, rx, |value| host.publish_json(value)).await;
        }));
        self.commands = Some(tx);
    }
}

impl Drop for Tailscale {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
    }
}

impl Native for Tailscale {
    fn start(&mut self, host: &Handle) -> Result<(), String> {
        self.writers = Mods::from_settings(host.settings(), "writers");
        self.start_watcher(host.clone(), SOCKET.to_owned());
        Ok(())
    }

    fn needs_tick(&self) -> bool {
        false
    }

    fn tick(&mut self, _: &Handle) {}

    fn receive(&mut self, _: &Handle, from: &str, message: Data) {
        if !self.writers.allows(from) {
            return;
        }
        let (Some(tx), Data::String(action)) = (&self.commands, message) else {
            return;
        };
        let command = match action.as_str() {
            "enable" => Command::Set(true),
            "disable" => Command::Set(false),
            "retry" => Command::Retry,
            _ => return,
        };
        let _ = tx.try_send(command);
    }
}

async fn serve(socket: &str, mut rx: mpsc::Receiver<Command>, mut publish: impl FnMut(&Value)) {
    let Ok(client) = Client::builder()
        .unix_socket(socket)
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(TIMEOUT)
        .build()
    else {
        publish(&unavailable(UNAVAILABLE));
        return;
    };
    loop {
        let Err(problem) = watch(&client, &mut rx, &mut publish).await else {
            return;
        };
        publish(&unavailable(problem));
        // No timer when Tailscale isn't installed. The menu offers Retry.
        loop {
            match rx.recv().await {
                Some(Command::Retry) => break,
                Some(Command::Set(_)) => continue,
                None => return,
            }
        }
    }
}

fn unavailable(problem: &str) -> Value {
    json!({"state":"Unavailable", "error":problem})
}

fn checked(response: reqwest::Result<Response>) -> ResultOf<Response> {
    let response = response.map_err(|_| UNAVAILABLE)?;
    match response.status() {
        StatusCode::OK => Ok(response),
        StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED => Err(DENIED),
        _ => Err("Tailscale rejected the request."),
    }
}

async fn status(client: &Client) -> ResultOf<Value> {
    let response = checked(
        client
            .get(format!("{API}/status?peers=false"))
            .timeout(TIMEOUT)
            .send()
            .await,
    )?;
    let data: Value = response.json().await.map_err(|_| UNAVAILABLE)?;
    let state = data["BackendState"].as_str().ok_or(UNAVAILABLE)?;
    let mut view = json!({"state":state});
    if state == "Running" {
        let ips = data["TailscaleIPs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str);
        if let Some(ip) = ips
            .filter_map(|s| s.parse::<std::net::IpAddr>().ok())
            .min_by_key(|ip| ip.is_ipv6())
        {
            view["ip"] = json!(ip);
        }
    }
    Ok(view)
}

async fn set(client: &Client, enabled: bool) -> ResultOf<()> {
    // MaskedPrefs: leave DNS, routes, exit node and every other choice alone.
    checked(
        client
            .patch(format!("{API}/prefs"))
            .timeout(TIMEOUT)
            .json(&json!({"WantRunningSet":true, "WantRunning":enabled}))
            .send()
            .await,
    )?;
    Ok(())
}

async fn watch(
    client: &Client,
    rx: &mut mpsc::Receiver<Command>,
    publish: &mut impl FnMut(&Value),
) -> ResultOf<()> {
    // Subscribe before reading the snapshot so a change between them is queued.
    // mask=2 requests NotifyInitialState, without per-packet engine updates.
    let request = client.get(format!("{API}/watch-ipn-bus?mask=2")).send();
    let mut stream = checked(
        tokio::time::timeout(TIMEOUT, request)
            .await
            .map_err(|_| UNAVAILABLE)?,
    )?;
    let mut line = Vec::new();
    let mut view = status(client).await?;
    publish(&view);
    loop {
        let mut error = None;
        tokio::select! {
            command = rx.recv() => {
                let Some(command) = command else { return Ok(()) };
                let Command::Set(enabled) = command else { continue };
                match (view["state"].as_str(), enabled) {
                    (Some("Running" | "Starting"), false) | (Some("Stopped"), true) => {},
                    _ => continue,
                }
                let mut pending = view.clone();
                pending["busy"] = json!(true);
                publish(&pending);
                error = set(client, enabled).await.err();
                // Always clear the pending indicator, even on a rejected write.
                view = pending;
            }
            chunk = stream.chunk() => {
                let bytes = chunk.map_err(|_| UNAVAILABLE)?.ok_or(UNAVAILABLE)?;
                if !changed(&mut line, &bytes)? {
                    continue;
                }
            }
        }
        let mut next = status(client).await?;
        if let Some(problem) = error {
            next["error"] = json!(problem);
        }
        if next != view {
            publish(&next);
            view = next;
        }
    }
}

// LocalAPI streams newline-delimited JSON. HTTP chunks may split or combine events.
fn changed(line: &mut Vec<u8>, bytes: &[u8]) -> ResultOf<bool> {
    let mut refresh = false;
    for part in bytes.split_inclusive(|b| *b == b'\n') {
        if line.len() + part.len() > 1024 * 1024 {
            return Err(UNAVAILABLE);
        }
        line.extend_from_slice(part);
        if !part.ends_with(b"\n") {
            continue;
        }
        let event: Value = serde_json::from_slice(line).map_err(|_| UNAVAILABLE)?;
        line.clear();
        refresh |= ["State", "Prefs", "LoginFinished"]
            .iter()
            .any(|key| !event[key].is_null());
    }
    Ok(refresh)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use {
        super::*,
        std::{
            io::{BufRead, BufReader, Read, Write},
            os::unix::net::{UnixListener, UnixStream},
            path::Path,
            sync::Arc,
            thread,
        },
    };

    #[test]
    fn only_the_widget_can_request_a_change() {
        let (tx, mut rx) = mpsc::channel(1);
        let mut provider = Tailscale {
            writers: ["tailscale"].into_iter().collect(),
            commands: Some(tx),
            worker: None,
        };
        let host = Handle::new("tailscale", Path::new("."), Data::Nil, Arc::new(|_| {}));
        provider.receive(&host, "other", "enable".into());
        provider.receive(&host, "tailscale#copy", "enable".into());
        provider.receive(&host, "tailscale", "logout".into());
        assert!(rx.try_recv().is_err());
        provider.receive(&host, "tailscale", "disable".into());
        assert_eq!(rx.try_recv(), Ok(Command::Set(false)));
        assert!(!provider.needs_tick());
    }

    #[test]
    #[ignore = "requires a running local tailscaled with read access"]
    fn live_read_only_status_and_shutdown() {
        let (tx, rx) = mpsc::channel(1);
        let mut sender = Some(tx);
        let mut received = false;
        crate::runtime().block_on(async {
            tokio::time::timeout(
                TIMEOUT,
                serve(SOCKET, rx, |view| {
                    assert_ne!(view["state"], "Unavailable", "{}", view["error"]);
                    assert!(view["state"].is_string());
                    received = true;
                    // Closing the only sender must wake the watcher without a timer.
                    sender.take();
                }),
            )
            .await
            .unwrap();
        });
        assert!(received);
    }

    #[test]
    fn notifications_can_cross_chunk_boundaries() {
        let mut line = Vec::new();
        assert!(!changed(&mut line, b"{\"State\":null}\n{\"St").unwrap());
        assert!(changed(&mut line, b"ate\":6}\n{\"Version\":\"1\"}\n").unwrap());
        assert!(line.is_empty());
        assert!(changed(&mut line, b"bad json\n").is_err());
    }

    fn accept(listener: &UnixListener, path: &str) -> (UnixStream, Vec<u8>) {
        let (mut stream, _) = listener.accept().unwrap();
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        let mut reader = BufReader::new(&mut stream);
        let mut lines = reader.by_ref().lines().map(Result::unwrap);
        assert_eq!(lines.next().unwrap(), format!("{path} HTTP/1.1"));
        let mut length = 0;
        for line in lines.take_while(|s| !s.is_empty()) {
            if let Some(n) = line.to_lowercase().strip_prefix("content-length: ") {
                length = n.parse().unwrap();
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).unwrap();
        (stream, body)
    }

    fn respond(listener: &UnixListener, state: &str) {
        let (mut stream, _) = accept(listener, "GET /localapi/v0/status?peers=false");
        let data =
            json!({"BackendState":state,"TailscaleIPs":["fd7a::1","100.64.0.2"],"User":"private"});
        write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{data}").unwrap();
    }

    #[test]
    fn unloading_cancels_a_pending_status_request() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("socket");
        let listener = UnixListener::bind(&path).unwrap();
        let (tx, events) = std::sync::mpsc::channel();
        let host = Handle::new(
            "tailscale",
            dir.path(),
            Data::Nil,
            Arc::new(move |event| {
                tx.send(event).unwrap();
            }),
        );
        let mut provider = Tailscale::default();
        provider.start_watcher(host, path.to_str().unwrap().to_owned());
        let (mut stream, _) = accept(&listener, "GET /localapi/v0/watch-ipn-bus?mask=2");
        write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").unwrap();
        let (mut status, _) = accept(&listener, "GET /localapi/v0/status?peers=false");
        // Before the drop: macOS refuses to set it on a socket whose peer closed.
        for socket in [&status, &stream] {
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
        }
        // Withhold the response. Dropping the provider must close both sockets
        // before the normal request timeout, without publishing an error.
        drop(provider);
        for socket in [&mut status, &mut stream] {
            assert_eq!(socket.read(&mut [0]).unwrap(), 0);
        }
        assert!(matches!(
            events.recv_timeout(TIMEOUT),
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected)
        ));
    }

    #[test]
    fn local_api_tracks_external_changes_and_masks_writes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("socket");
        let listener = UnixListener::bind(&path).unwrap();
        let (tx, rx) = mpsc::channel(1);
        let (updates, events) = std::sync::mpsc::channel();
        let worker = thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(serve(path.to_str().unwrap(), rx, |value| {
                    updates.send(value.clone()).unwrap()
                }));
        });
        let (mut stream, _) = accept(&listener, "GET /localapi/v0/watch-ipn-bus?mask=2");
        write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n").unwrap();
        let next = || events.recv_timeout(TIMEOUT).unwrap();
        respond(&listener, "Stopped");
        assert_eq!(next(), json!({"state":"Stopped"}));
        for enabled in [true, false] {
            tx.blocking_send(Command::Set(enabled)).unwrap();
            assert_eq!(next()["busy"], true);
            let (mut patch, body) = accept(&listener, "PATCH /localapi/v0/prefs");
            assert_eq!(
                serde_json::from_slice::<Value>(&body).unwrap(),
                json!({"WantRunning":enabled,"WantRunningSet":true})
            );
            let code = if enabled {
                "200 OK"
            } else {
                "403 Forbidden"
            };
            write!(
                patch,
                "HTTP/1.1 {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            respond(&listener, "Running");
            let mut expected = json!({"state":"Running","ip":"100.64.0.2"});
            if !enabled {
                expected["error"] = json!(DENIED);
            }
            assert_eq!(next(), expected);
        }
        writeln!(stream, "{{\"State\":5}}").unwrap();
        respond(&listener, "Stopped");
        assert_eq!(next(), json!({"state":"Stopped"}));
        drop(stream);
        assert_eq!(next()["state"], "Unavailable");
        drop(tx);
        worker.join().unwrap();
    }
}
