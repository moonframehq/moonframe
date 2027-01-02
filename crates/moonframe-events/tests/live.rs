//! The provider as the app runs it, with the real relay, ntfy.sh and GitHub,
//! and made-up events. Ignored: it needs the network, and a keyring and a
//! state folder that are not the user's, so run it with
//! `scripts/events-live.sh`.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]

use {
    moonframe_connections::shared,
    moonframe_providers::{Event, Natives, ProviderOptions, Providers, from_json, to_json},
    serde_json::{Value, json},
    std::{
        path::Path,
        process::{Command, Stdio},
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

const PAGE: &str = "settings-connections";
const WINDOW: &str = "window-1#shown/console-window#c";
const MOST: Duration = Duration::from_secs(40);

fn any(list: &Value, wanted: impl Fn(&Value) -> bool) -> bool {
    list.as_array().is_some_and(|list| list.iter().any(wanted))
}

struct App {
    providers: Providers,
    sent: mpsc::Receiver<(String, Value)>,
}

fn app(data: &Path) -> App {
    let (sender, sent) = mpsc::channel();
    let mut natives = Natives::new();
    natives.insert("events".to_owned(), Arc::new(moonframe_events::native));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/simple");
    let providers = Providers::start_configured(
        root.into(),
        data.join("build"),
        Arc::new(move |event| match event {
            Event::Sent { to, msg, .. } => drop(sender.send((to, to_json(&msg)))),
            Event::Failed { provider, problem } if provider == "events" => {
                panic!("events: {problem}")
            },
            _ => {},
        }),
        natives,
        Some(["events".to_owned()].into()),
        ProviderOptions {
            data_dir: Some(data.to_owned()),
            ..ProviderOptions::default()
        },
    );
    App { providers, sent }
}

impl App {
    fn say(&mut self, from: &str, message: &Value) {
        let message = from_json(message).unwrap();
        self.providers.send("events", from, message).unwrap();
    }

    /// What `to` is told first that `wanted` takes.
    fn hear(&self, to: &str, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + MOST;
        let mut last = Value::Null;
        while let Ok((who, told)) = self
            .sent
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            if who != to {
                continue;
            }
            if wanted(&told) {
                return told;
            }
            last = told;
        }
        panic!("{to} never heard {what}, last: {last:.2000}");
    }

    /// What the window is told once `wanted` takes it, if it is so already too.
    fn see(&mut self, what: &str, wanted: impl Fn(&Value) -> bool) -> Value {
        self.say(WINDOW, &json!({ "show": {} }));
        self.hear(WINDOW, what, |told| wanted(&told["events"]))["events"].take()
    }

    /// Waits for a line with `title`.
    fn line(&mut self, title: &str) -> Value {
        let mut told = self.see(title, |log| {
            any(&log["lines"], |line| line["title"] == title)
        });
        let lines = told["lines"].as_array_mut().unwrap();
        lines
            .iter_mut()
            .find(|line| line["title"] == title)
            .unwrap()
            .take()
    }

    /// Waits until the relay takes what is sent to the source `title`.
    fn listens(&mut self, title: &str) {
        self.see("that it listens", |log| {
            any(&log["sources"], |one| {
                one["title"] == title && (one["status"] == "live" || one["status"] == "waiting")
            })
        });
    }

    /// Connects a source, and gives the address its service is to send to.
    fn connect(&mut self, source: &Value) -> String {
        self.say(PAGE, &json!({ "add": source }));
        let told = self.hear(PAGE, "what it is to set up", |told| {
            assert_ne!(told["ok"], false, "{told}");
            told["connect"]["setup"]["title"] == source["title"]
        });
        told["connect"]["setup"]["url"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

/// Posts `body` as a service would, and says whether it was taken.
fn post(url: &str, body: &Value) -> bool {
    let told = Command::new("curl")
        .args(["-s", "-m", "20", "-o", "/dev/null", "-w", "%{http_code}"])
        .args(["-H", "Content-Type: application/json", "-d"])
        .args([&body.to_string(), url])
        .stderr(Stdio::inherit())
        .output()
        .unwrap();
    println!("told {}", String::from_utf8_lossy(&told.stdout));
    told.stdout.starts_with(b"2")
}

#[test]
#[ignore = "needs the network and a keyring of its own: scripts/events-live.sh"]
fn events_arrive_live_and_after_a_time_away() {
    assert!(
        std::env::var_os("EVENTS_LIVE").is_some(),
        "run scripts/events-live.sh, which keeps this out of your own keyring"
    );
    let data = tempfile::tempdir().unwrap();
    shared().identify_parts(|name| Some(format!("the one {name}")));
    shared().ask_through(|_| Ok(true));

    let mut first = app(data.path());
    first.say(PAGE, &json!({ "watch": true }));
    let hook = first.connect(&json!({ "kind": "webhook", "title": "Made up" }));
    let topic = first.connect(&json!({ "kind": "ntfy", "title": "Topic" }));
    first.connect(&json!({ "kind": "github", "title": "Public", "repos": "rust-lang/mdBook" }));
    first.see("the log", |log| log["state"] == "ready");
    first.listens("Made up");

    let begun = Instant::now();
    let fire = json!({ "title": "Oven", "text": "too hot", "state": "firing" });
    assert!(post(&hook, &fire));
    assert_eq!(first.line("Oven")["text"], "too hot");
    println!("a webhook took {:?}", begun.elapsed());
    let plain = json!({ "topic": topic.rsplit('/').next(), "title": "Kettle", "message": "boils" });
    assert!(post("https://ntfy.sh/", &plain));
    first.line("Kettle");
    first.see("GitHub's runs", |log| {
        let of_it = |line: &Value| {
            line["thing"]
                .as_str()
                .is_some_and(|thing| thing.contains("mdBook"))
        };
        any(&log["lines"], of_it)
    });

    // Closed: the relay says so, and ntfy keeps what comes.
    first.providers.shutdown();
    drop(first);
    assert!(!post(&hook, &json!({ "title": "Nobody hears" })));
    let plain = json!({ "topic": topic.rsplit('/').next(), "title": "While away", "message": "x" });
    assert!(post("https://ntfy.sh/", &plain));

    let mut again = app(data.path());
    // The yes was kept, so nobody is asked.
    shared().ask_through(|_| panic!("asked again"));
    again.line("While away");
    again.line("Oven");
    // The address given out is still good.
    again.listens("Made up");
    assert!(post(&hook, &json!({ "title": "Back" })));
    again.line("Back");

    again.say(PAGE, &json!({ "watch": true }));
    let told = again.hear(PAGE, "the sources", |told| told["connect"].is_object());
    for one in told["connect"]["sources"].as_array().unwrap() {
        again.say(PAGE, &json!({ "remove": one["id"] }));
    }
    again.see("that it is empty", |log| log["state"] == "empty");
    again.providers.shutdown();
}
