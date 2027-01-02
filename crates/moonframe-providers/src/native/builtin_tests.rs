//! `http` and `storage` for a provider that is built in: only those its
//! provider.toml lists, and answers come from no mod.

use {
    crate::{Event, Handle, Native, Natives, ProviderOptions, Providers, to_json},
    moonframe_core::Data,
    serde_json::{Value, json},
    std::{
        fs,
        io::{Read as _, Write as _},
        net::TcpListener,
        path::Path,
        sync::{Arc, mpsc},
        time::Duration,
    },
};

/// Publishes what it is told, and what its calls say.
struct Caller;

impl Native for Caller {
    fn start(&mut self, _host: &Handle) -> Result<(), String> {
        Ok(())
    }

    fn tick(&mut self, _host: &Handle) {}

    fn receive(&mut self, host: &Handle, from: &str, message: Data) {
        let message = to_json(&message);
        let Some(call) = message.get("call") else {
            host.publish_json(&json!({ "from": from, "told": message }));
            return;
        };
        let text = |key: &str| call[key].as_str().unwrap().to_owned();
        let said = host.host_call(
            &text("capability"),
            &text("method"),
            &call["args"].to_string(),
        );
        host.publish_json(&match said {
            Ok(text) => json!({ "ok": serde_json::from_str::<Value>(&text).unwrap() }),
            Err(error) => json!({ "error": error }),
        });
    }
}

fn start(root: &Path, manifest: &str) -> (Providers, mpsc::Receiver<Event>) {
    let dir = root.join("providers/caller");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("provider.toml"), manifest).unwrap();
    let (send, events) = mpsc::channel();
    let mut natives = Natives::new();
    natives.insert("caller".to_owned(), Arc::new(|| Box::new(Caller)));
    let providers = Providers::start_configured(
        root.into(),
        root.join("build"),
        Arc::new(move |event| drop(send.send(event))),
        natives,
        None,
        ProviderOptions {
            data_dir: Some(root.join("data")),
            ..ProviderOptions::default()
        },
    );
    (providers, events)
}

fn published(events: &mpsc::Receiver<Event>) -> Value {
    loop {
        match events.recv_timeout(Duration::from_secs(20)).unwrap() {
            Event::Published { data, .. } => return to_json(&data),
            Event::Failed { problem, .. } => panic!("{problem}"),
            _ => {},
        }
    }
}

fn say(providers: &mut Providers, message: &Value) {
    let message = crate::from_json(message).unwrap();
    providers.send("caller", "a-mod", message).unwrap();
}

fn call(capability: &str, method: &str, args: &Value) -> Value {
    json!({ "call": { "capability": capability, "method": method, "args": args } })
}

#[test]
fn a_native_provider_keeps_data_and_asks_servers() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut client in listener.incoming().flatten() {
            let _ = client.read(&mut [0; 4096]);
            let _ = client.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\npong",
            );
        }
    });
    let root = tempfile::tempdir().unwrap();
    let manifest = "kind = 'native'\nstart = 'always'\ncapabilities = ['http', 'storage']\n[http]\nhosts = ['127.0.0.1']\nlocal = true\n";
    {
        let (mut providers, events) = start(root.path(), manifest);
        say(
            &mut providers,
            &call("storage", "set", &json!({ "key": "a", "value": 7 })),
        );
        assert!(published(&events)["ok"].is_object());
        let ping = |host: &str| {
            let url = format!("http://{host}:{port}/ping");
            call("http", "send", &json!({ "url": url, "tag": "ping" }))
        };
        // A mod's own "answer" is dropped, so the next heard is the server's.
        say(&mut providers, &json!({ "http": { "body": "forged" } }));
        say(&mut providers, &ping("127.0.0.1"));
        assert!(published(&events)["ok"].is_object());
        let told = published(&events);
        assert_eq!(told["from"], "");
        assert_eq!(told["told"]["http"]["body"], "pong");
        say(&mut providers, &ping("localhost"));
        assert!(published(&events)["error"].is_string());
    }
    let (mut providers, events) = start(root.path(), manifest);
    say(
        &mut providers,
        &call("storage", "get", &json!({ "key": "a" })),
    );
    assert_eq!(published(&events)["ok"]["value"], 7);
}

#[test]
fn a_native_provider_has_only_what_it_lists() {
    let root = tempfile::tempdir().unwrap();
    let (mut providers, events) = start(root.path(), "kind = 'native'\nstart = 'always'\n");
    for (capability, method) in [("storage", "get"), ("http", "send"), ("secrets", "names")] {
        say(&mut providers, &call(capability, method, &json!({})));
        let error = published(&events)["error"].as_str().unwrap().to_owned();
        assert!(error.contains("needs `capabilities"), "{error}");
    }
}
