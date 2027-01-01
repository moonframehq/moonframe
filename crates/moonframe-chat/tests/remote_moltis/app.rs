//! Drive the actual Simple chat provider through its public native interface.
use {
    moonframe_providers::{Editable, Event, Handle, Native, from_json, to_json},
    serde_json::{Value, json},
    std::{
        fs,
        path::Path,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

const PAGE: &str = "settings-models/simple-models#page";
pub(super) const HOST: &str = "1234567890abcdef1234567890abcdef";

pub(super) struct App {
    chats: Box<dyn Native>,
    handle: Handle,
    events: mpsc::Receiver<Event>,
    state: Value,
}

impl App {
    pub(super) fn open() -> Self {
        moonframe_providers::set_profile("simple");
        let home = Path::new("/client");
        fs::create_dir_all(home.join("user/mods")).unwrap();
        moonframe_providers::set_editable(Editable {
            layers: vec![("user".into(), home.join("user"))],
            ..Editable::default()
        });
        sheprd_client::store_saved_host(false, &sheprd_client::SavedHost {
            id: HOST.into(),
            label: "Remote lab".into(),
            target: "approved".into(),
            session: "default".into(),
            enabled: true,
        })
        .unwrap();
        let (send, events) = mpsc::channel();
        let settings = json!({
            "starters": ["shell"], "cwd": "user:mods", "agent":"claude", "asks":true,
            "builds":true, "history":true, "models":"settings-models",
        });
        let handle = Handle::new(
            "chat",
            home,
            from_json(&settings).unwrap(),
            Arc::new(move |event| {
                let _ = send.send(event);
            }),
        );
        let mut chats = moonframe_chat::native();
        chats.start(&handle).unwrap();
        let mut app = Self {
            chats,
            handle,
            events,
            state: Value::Null,
        };
        let ready = app.published("local inventory and saved host", |state| {
            state["controls"]["moltis"]["name"] == "Moltis" && state["hosts"][0]["id"] == HOST
        });
        assert_eq!(
            ready["program"],
            "/bundle/share/moonframe-simple/sheprd-acp"
        );
        app
    }

    fn wait(&mut self, what: &str, found: impl Fn(&str, &Value) -> bool) -> Value {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let chat = &self.state["chats"][0];
            assert!(
                Instant::now() < deadline,
                "waiting for {what}, local agent {}, remote {}, status {}, error {}, away {}",
                self.state["controls"]["moltis"]["name"],
                self.state["hosts"][0]["state"],
                chat["status"],
                chat["error"],
                chat["host"]["away"]
            );
            self.chats.tick(&self.handle);
            let (target, data) = match self.events.recv_timeout(Duration::from_millis(15)) {
                Ok(Event::Published { data, .. }) => (String::new(), to_json(&data)),
                Ok(Event::Sent { to, msg, .. }) => (to, to_json(&msg)),
                _ => continue,
            };
            assert!(!data.to_string().contains("synthetic-local-only"));
            if target.is_empty() {
                // Chat state can change while awaiting a settings reply.
                self.state = data.clone();
            }
            if found(&target, &data) {
                return data;
            }
        }
    }

    pub(super) fn published(&mut self, what: &str, found: impl Fn(&Value) -> bool) -> Value {
        if !self.state.is_null() && found(&self.state) {
            return self.state.clone();
        }
        self.wait(what, |target, data| target.is_empty() && found(data))
    }

    pub(super) fn send_settings(&mut self, body: Value) {
        self.chats.receive(
            &self.handle,
            PAGE,
            from_json(&json!({"models":body})).unwrap(),
        );
    }

    pub(super) fn settings(&mut self, body: Value) -> Value {
        let ticket = body["ticket"].as_str().unwrap().to_owned();
        self.send_settings(body);
        self.wait(&ticket, |target, v| {
            target == PAGE && v["ticket"] == ticket && v["event"] != "progress"
        })
    }

    pub(super) fn action(&mut self, name: &str, body: Value) -> Value {
        self.chats
            .receive(&self.handle, "shell", from_json(&body).unwrap());
        self.wait(name, |target, v| target == "shell" && v["action"] == name)
    }
}
