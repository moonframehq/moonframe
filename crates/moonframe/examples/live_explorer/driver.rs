//! Optional trusted host-side human-operator driver for automated GPUI/Rune
//! trials (`MOONFRAME_EXPLORER_DRIVER=<unix_socket>`). Completely separate from
//! the unfamiliar agent's public stdin/stdout protocol: sends only real user
//! UI messages (`select`, `toggle`, `width`, `edit`, `reject`, `approve`).

#[cfg(unix)]
use {
    crate::journey::window::FILES_OWNER,
    moonframe_core::SHELL,
    moonframe_providers::{Handle, from_json},
    serde_json::{Value, json},
    std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
        path::PathBuf,
        thread,
    },
};

#[cfg(not(unix))]
use {moonframe_providers::Handle, std::path::PathBuf};

#[cfg(unix)]
fn dispatch(host: &Handle, cmd: &Value) -> Result<(), &'static str> {
    let human = cmd["human"].as_str().ok_or("missing human action")?;
    let (to, payload) = match human {
        "select" => {
            let path = cmd["path"].as_str().ok_or("missing path")?;
            (FILES_OWNER, json!({"select": path, "root": "/sample"}))
        },
        "expand" => {
            let path = cmd["path"].as_str().ok_or("missing path")?;
            (FILES_OWNER, json!({"toggle": path}))
        },
        "width" => {
            let width = cmd["width"].as_u64().ok_or("missing width")?;
            (SHELL, json!({"width": width}))
        },
        "goal" => {
            let text = cmd["text"].as_str().ok_or("missing text")?;
            (SHELL, json!({"edit": true, "value": text}))
        },
        "reject" => (SHELL, json!({"op": "reject"})),
        "approve" => (SHELL, json!({"op": "approve"})),
        _ => return Err("unknown human action"),
    };
    let data = from_json(&payload).map_err(|_| "invalid payload")?;
    host.send(to, data);
    Ok(())
}

#[cfg(unix)]
pub(crate) fn start(path: PathBuf, host: Handle) -> Result<(), String> {
    let stream = UnixStream::connect(&path).map_err(|e| format!("driver connect: {e}"))?;
    let writer = stream
        .try_clone()
        .map_err(|e| format!("driver clone: {e}"))?;
    thread::Builder::new()
        .name("explorer-driver".into())
        .spawn(move || {
            let mut reader = BufReader::new(stream);
            let mut writer = writer;
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {},
                }
                let reply = match serde_json::from_str::<Value>(&line) {
                    Ok(cmd) => match dispatch(&host, &cmd) {
                        Ok(()) => json!({"ok": true}),
                        Err(err) => json!({"ok": false, "error": err}),
                    },
                    Err(_) => json!({"ok": false, "error": "invalid json"}),
                };
                if writeln!(writer, "{reply}").is_err() || writer.flush().is_err() {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(not(unix))]
pub(crate) fn start(_path: PathBuf, _host: Handle) -> Result<(), String> {
    Err("driver socket requires unix".into())
}
