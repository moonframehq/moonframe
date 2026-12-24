//! The provider as an app runs it, with feeds served from this machine.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::*,
    moonframe_providers::{Event, from_json},
    serde_json::Value,
    std::{
        io::{BufRead as _, BufReader, Write as _},
        net::TcpListener,
        path::Path,
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    },
};

const FEED: &str = r#"<rss version="2.0"><channel><title>Notes</title>
<item><guid>1</guid><title>First</title><link>https://example.com/1</link>
<description>&lt;p&gt;Hello &lt;b&gt;there&lt;/b&gt;&lt;/p&gt;</description></item></channel></rss>"#;
const PAGE: &str =
    r#"<html><link rel="alternate" type="application/rss+xml" href="/feed.xml"></html>"#;

/// Serves a page, its feed (once: then 304 to who has it) and failures.
fn serve() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let unchanged = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&unchanged);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let head: Vec<String> = BufReader::new(stream.try_clone().unwrap())
                .lines()
                .map_while(Result::ok)
                .take_while(|line| !line.is_empty())
                .collect();
            let known = head
                .iter()
                .any(|line| line.to_ascii_lowercase().starts_with("if-none-match"));
            let path = head[0].split(' ').nth(1).unwrap();
            let (status, body) = match path.split('?').next().unwrap() {
                "/feed.xml" if known => {
                    count.fetch_add(1, Ordering::SeqCst);
                    ("304 Not Modified", "")
                },
                "/feed.xml" => ("200 OK", FEED),
                "/" => ("200 OK", PAGE),
                _ => ("404 Not Found", ""),
            };
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nETag: \"a\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (address, unchanged)
}

struct Rig {
    feeds: Feeds,
    host: Handle,
    seen: Arc<Mutex<Vec<Event>>>,
}

impl Rig {
    fn new(folder: &Path) -> Self {
        let seen = Arc::new(Mutex::new(Vec::new()));
        let events: moonframe_providers::Events = {
            let seen = Arc::clone(&seen);
            Arc::new(move |event| seen.lock().unwrap().push(event))
        };
        let settings =
            from_json(&json!({ "writers": ["news"], "components": ["window-*/feed-reader"] }))
                .unwrap();
        let host = Handle::new("feeds", folder, settings, events);
        let mut feeds = Feeds::new(
            folder.join("feeds.sqlite"),
            Fetcher::reaching(|_| true, true),
        );
        feeds.start(&host).unwrap();
        Self { feeds, host, seen }
    }

    /// The answer to `message`.
    fn ask(&mut self, from: &str, message: &Value) -> Value {
        self.seen.lock().unwrap().clear();
        self.feeds
            .receive(&self.host, from, from_json(message).unwrap());
        self.wait(|event| match event {
            Event::Sent { to, msg, .. } => {
                assert_eq!(to, from);
                Some(to_json(msg))
            },
            _ => None,
        })
    }

    /// `app.feeds` once `is` holds of it.
    fn shared(&self, is: impl Fn(&Value) -> bool) -> Value {
        self.wait(|event| match event {
            Event::Published { data, .. } => Some(to_json(data)).filter(|data| is(data)),
            _ => None,
        })
    }

    fn wait(&self, find: impl Fn(&Event) -> Option<Value>) -> Value {
        for _ in 0..1000 {
            if let Some(found) = self.seen.lock().unwrap().iter().rev().find_map(&find) {
                return found;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("nothing came: {:?}", self.seen.lock().unwrap());
    }
}

#[test]
fn a_page_s_feed_is_followed_read_and_kept() {
    const MOD: &str = "news/feed-reader#main";
    let folder = tempfile::tempdir().unwrap();
    let (server, unchanged) = serve();
    let mut rig = Rig::new(folder.path());

    let added = rig.ask(MOD, &json!({ "add": server, "id": "mine" }));
    assert_eq!(added["ok"], true, "{added}");
    assert_eq!(added["reply"], "mine");
    let shared = rig.shared(|data| data["unread"] == 1);
    assert_eq!(shared["feeds"][0]["id"], added["feed"]);
    assert_eq!(shared["entries"][0]["excerpt"], "Hello there");

    // By the page's address, which is not the feed's own.
    let followed = rig.ask(MOD, &json!({ "followed": server }));
    assert_eq!(followed["feed"], added["feed"]);
    assert_eq!(followed["address"], server.as_str());
    let other = rig.ask(MOD, &json!({ "followed": "https://other.example" }));
    assert_eq!(other["ok"], true);
    assert_eq!(other["feed"], Value::Null);

    let entry = &shared["entries"][0]["id"];
    let opened = rig.ask(MOD, &json!({ "open": entry }));
    assert_eq!(opened["article"]["html"], "<p>Hello <b>there</b></p>");
    assert_eq!(opened["article"]["link"], "https://example.com/1");
    rig.shared(|data| data["unread"] == 0);
    assert_eq!(
        rig.ask(MOD, &json!({ "star": entry, "on": true }))["ok"],
        true
    );
    rig.shared(|data| data["entries"][0]["starred"] == true);

    assert_eq!(rig.ask(MOD, &json!({ "refresh": true }))["ok"], true);
    rig.shared(|data| data["refreshing"] == false);
    assert_eq!(
        unchanged.load(Ordering::SeqCst),
        1,
        "asked with what it had"
    );
    for _ in 0..5 {
        assert_eq!(rig.ask(MOD, &json!({ "refresh": true }))["ok"], true);
    }
    thread::sleep(Duration::from_millis(200));
    assert_eq!(unchanged.load(Ordering::SeqCst), 1, "not again at once");

    drop(rig);
    let mut rig = Rig::new(folder.path());
    let shared = rig.shared(|_| true);
    assert_eq!(shared["entries"][0]["read"], true, "kept across launches");
    assert_eq!(
        rig.ask(MOD, &json!({ "remove": added["feed"] }))["ok"],
        true
    );
    rig.shared(|data| data["feeds"] == json!([]));
}

#[test]
fn what_cannot_be_done_is_answered() {
    let folder = tempfile::tempdir().unwrap();
    let (server, _) = serve();
    let mut rig = Rig::new(folder.path());
    let error = |answer: Value| {
        assert_eq!(answer["ok"], false, "{answer}");
        answer["error"].as_str().unwrap().to_owned()
    };
    assert!(error(rig.ask("other", &json!({ "add": server }))).contains("writers"));
    // A copy of a listed mod, which any mod may mount.
    assert!(error(rig.ask("news#2", &json!({ "add": server }))).contains("writers"));
    // A chat's window may only through the reader it draws.
    let asked = json!({ "followed": server });
    assert!(error(rig.ask("window-3", &asked)).contains("writers"));
    assert!(error(rig.ask("window-3/table#t", &asked)).contains("writers"));
    assert_eq!(
        rig.ask("window-3#shown/feed-reader#nyt", &asked)["ok"],
        true
    );
    let missing = json!({ "add": format!("{server}/missing") });
    assert!(error(rig.ask("news", &missing)).contains("404"));
    assert!(error(rig.ask("news", &json!({ "add": "no spaces please" }))).contains("web address"));
    assert!(error(rig.ask("news", &json!({ "open": "12" }))).contains("no longer"));
    assert!(error(rig.ask("news", &json!({ "remove": 1 }))).contains("id"));
}

#[test]
fn many_feeds_asked_for_at_once_all_come() {
    let folder = tempfile::tempdir().unwrap();
    let (server, _) = serve();
    let mut rig = Rig::new(folder.path());
    for n in 0..30 {
        let add = json!({ "add": format!("{server}/feed.xml?{n}") });
        rig.feeds
            .receive(&rig.host, "news", from_json(&add).unwrap());
    }
    rig.shared(|data| {
        data["feeds"]
            .as_array()
            .is_some_and(|feeds| feeds.len() == 30)
    });
}

#[test]
fn many_feeds_with_news_are_told_together() {
    let folder = tempfile::tempdir().unwrap();
    let (server, _) = serve();
    let none = crate::fetch::Validators::default();
    {
        let mut store = Store::open(&folder.path().join("feeds.sqlite")).unwrap();
        let empty = crate::parse::Feed {
            title: "Old".to_owned(),
            site: None,
            items: Vec::new(),
        };
        // Due at once, and each will have news.
        for n in 0..40 {
            let url = format!("{server}/feed.xml?{n}");
            store.add(&url, &empty, &none, 0, 0).unwrap();
        }
    }
    let rig = Rig::new(folder.path());
    rig.shared(|data| data["refreshing"] == false && data["unread"] == 40);
    let told = rig.seen.lock().unwrap();
    let told = told
        .iter()
        .filter(|event| matches!(event, Event::Published { .. }));
    assert!(told.count() < 10, "not once for each");
}
