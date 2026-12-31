#![allow(clippy::unwrap_used)]
use {
    super::{
        streams::{Source, Streams, held},
        *,
    },
    moonframe_events::{Event as Published, News},
    std::{
        collections::BTreeMap,
        sync::{
            Arc, Mutex,
            atomic::{AtomicBool, Ordering},
        },
    },
};

#[derive(Clone, Default)]
pub(in super::super) struct Store(
    Arc<Mutex<Vec<Published>>>,
    Arc<Mutex<String>>,
    /// Whose the newest event is at the next look, if not the package's above.
    Arc<Mutex<Option<String>>>,
    /// Whether reading an event fails.
    Arc<Mutex<bool>>,
);

impl Store {
    pub(in super::super) fn publish(&self, seq: i64) {
        held(&self.0).push(event("weather/reading", seq));
    }

    pub(in super::super) fn comes_from(&self, package: &str) {
        *held(&self.1) = package.into();
    }

    pub(in super::super) fn fails(&self, on: bool) {
        *held(&self.3) = on;
    }
}

impl Source for Store {
    fn streams(&self) -> Result<BTreeMap<String, String>, String> {
        let package = held(&self.1).clone();
        let all = held(&self.0);
        Ok(all
            .iter()
            .map(|e| (e.stream.clone(), package.clone()))
            .collect())
    }

    fn latest(&self, stream: &str) -> Result<Option<(Published, String)>, String> {
        if *held(&self.3) {
            return Err("the disk is busy".into());
        }
        let other = held(&self.2).take();
        let package = other.unwrap_or_else(|| held(&self.1).clone());
        let all = held(&self.0);
        let newest = all.iter().rev().find(|e| e.stream == stream);
        Ok(newest.map(|event| (event.clone(), package)))
    }

    fn listen_elsewhere(&self) {}
}

/// The stream `weather/reading` with an event, told to the service in `home`.
pub(in super::super) fn weather(home: &Home) -> (Streams, Store) {
    let store = Store::default();
    store.publish(1);
    let kept = store.clone();
    let home = home.clone();
    let tell = Box::new(move |op: &str, args| home.tell_streams(op, &args));
    let news = mpsc::channel().1;
    let on = Box::new(|| true);
    (Streams::with(Box::new(store), tell, on, news), kept)
}

/// A store, the service's side of what it was told, and the way to publish.
struct Rig {
    store: Store,
    told: mpsc::Receiver<(String, V)>,
    publish: Sender<News>,
    streams: Streams,
    /// The packages another copy of the app tells the service of next.
    elsewhere: Arc<Mutex<Option<V>>>,
    /// Whether the user has schedules on.
    on: Arc<AtomicBool>,
}

fn rig(watched: &'static [&'static str]) -> Rig {
    let store = Store::default();
    let elsewhere: Arc<Mutex<Option<V>>> = Arc::default();
    let says = Arc::clone(&elsewhere);
    let (tell, told) = mpsc::channel();
    let (publish, published) = mpsc::channel();
    let listed = Mutex::new(V::Null);
    let service = move |op: &str, args: V| {
        // As the service: only an event of the package listed last.
        let mut listed = held(&listed);
        if op == "streams" {
            *listed = args["packages"].clone();
        }
        let stream = args["stream"].as_str().unwrap_or_default();
        let refused = op == "stream" && args["package"] != listed[stream];
        tell.send((op.to_owned(), args))?;
        // Another copy of the app says whose it is by then.
        if let Some(other) = held(&says).take() {
            *listed = other;
        }
        Ok(json!({"watched":watched,"refused":refused}))
    };
    let on = Arc::new(AtomicBool::new(true));
    let is_on = Arc::clone(&on);
    let streams = Streams::with(
        Box::new(store.clone()),
        Box::new(service),
        Box::new(move || is_on.load(Ordering::Acquire)),
        published,
    );
    Rig {
        store,
        told,
        publish,
        streams,
        elsewhere,
        on,
    }
}

fn event(stream: &str, seq: i64) -> Published {
    Published {
        stream: stream.into(),
        seq,
        by: "weather".into(),
        at: 1_800_000_000,
        data: json!({"n":seq}),
    }
}

impl Rig {
    fn event(&self, stream: &str, seq: i64) {
        let event = event(stream, seq);
        held(&self.store.0).push(event.clone());
        self.publish.send(News::Published(event)).unwrap();
    }

    fn next(&self) -> (String, V) {
        self.told.recv_timeout(Duration::from_secs(10)).unwrap()
    }
}

#[test]
fn what_was_published_while_no_one_watched_is_caught_up_on() {
    let rig = rig(&["weather/reading"]);
    // Before the service is reached, nothing is sent to it.
    rig.event("weather/reading", 1);
    rig.event("weather/reading", 2);
    rig.streams.sync().unwrap();
    assert_eq!(
        rig.next(),
        (
            "streams".into(),
            json!({"streams":["weather/reading"],"packages":{"weather/reading":""}})
        )
    );
    let (op, newest) = rig.next();
    assert_eq!((op.as_str(), &newest["seq"]), ("stream", &json!(2)));
    assert_eq!(newest["result"]["event"]["data"], json!({"n":2}));
    assert_eq!(newest["result"]["event"]["plugin"], "weather");
}

#[test]
fn only_a_watched_stream_is_handed_over_and_a_new_one_is_named() {
    let rig = rig(&["weather/reading"]);
    rig.event("weather/reading", 1);
    rig.event("other/news", 1);
    rig.streams.sync().unwrap();
    rig.next();
    rig.next();
    rig.event("other/news", 2);
    rig.event("weather/reading", 2);
    let (op, told) = rig.next();
    assert_eq!(
        (op.as_str(), &told["stream"]),
        ("stream", &json!("weather/reading"))
    );
    rig.event("third/one", 1);
    let named = std::iter::from_fn(|| Some(rig.next())).find(|(op, _)| op == "streams");
    assert!(
        named.unwrap().1["streams"]
            .to_string()
            .contains("third/one")
    );
}

#[test]
fn data_too_large_for_a_check_is_left_out_and_said_so() {
    let rig = rig(&["weather/reading"]);
    held(&rig.store.0).push(Published {
        stream: "weather/reading".into(),
        seq: 1,
        by: "weather".into(),
        at: 0,
        data: json!("x".repeat(40_000)),
    });
    rig.streams.sync().unwrap();
    rig.next();
    let event = rig.next().1["result"]["event"].take();
    assert!(event["data"].is_null());
    assert!(event["left_out"].as_str().unwrap().contains("too large"));
}

#[test]
fn another_plugin_under_the_same_name_is_said_before_its_events() {
    let rig = rig(&["weather/reading"]);
    *held(&rig.store.1) = "packages/a".into();
    // Not published as well: heard after `sync`, it would be told again.
    held(&rig.store.0).push(event("weather/reading", 1));
    rig.streams.sync().unwrap();
    assert_eq!(rig.next().1["packages"]["weather/reading"], "packages/a");
    assert_eq!(rig.next().1["seq"], 1);
    *held(&rig.store.1) = "packages/b".into();
    rig.event("weather/reading", 2);
    let (op, told) = rig.next();
    assert_eq!(
        (op.as_str(), &told["packages"]["weather/reading"]),
        ("streams", &json!("packages/b"))
    );
    assert_eq!(rig.next().1["seq"], 2);
}

/// Another copy of the app may have another package of the name, and publish
/// between two looks at the store.
#[test]
fn an_event_goes_only_with_the_package_it_was_read_with() {
    let rig = rig(&["weather/reading"]);
    *held(&rig.store.1) = "a".into();
    // Not published as well: heard after `sync`, it would be told again.
    held(&rig.store.0).push(event("weather/reading", 1));
    rig.streams.sync().unwrap();
    assert_eq!(
        (rig.next().0, rig.next().0),
        ("streams".into(), "stream".into())
    );

    *held(&rig.store.2) = Some("b".into());
    rig.event("weather/reading", 2);
    // Not handed over as it was read: the packages are said again first.
    let (op, said) = rig.next();
    assert_eq!(
        (op.as_str(), &said["packages"]["weather/reading"]),
        ("streams", &json!("a"))
    );
    assert_eq!(rig.next().1["seq"], 2);
}

#[test]
fn what_the_service_refuses_is_told_again_once_the_packages_are() {
    let rig = rig(&["weather/reading"]);
    *held(&rig.store.1) = "a".into();
    rig.event("weather/reading", 1);
    *held(&rig.elsewhere) = Some(json!({"weather/reading":"b"}));
    rig.streams.sync().unwrap();
    let told: Vec<_> = (0..4).map(|_| rig.next().0).collect();
    assert_eq!(told, ["streams", "stream", "streams", "stream"]);
}

/// Turned off, a plugin's last event must not wake a chat at the next check.
#[test]
fn a_plugin_turned_off_is_said_at_once() {
    let rig = rig(&["weather/reading"]);
    // Not published as well: heard after `sync`, it would be told again.
    held(&rig.store.0).push(event("weather/reading", 1));
    rig.streams.sync().unwrap();
    rig.next();
    rig.next();
    held(&rig.store.0).clear();
    rig.publish.send(News::Packages).unwrap();
    let (op, said) = rig.next();
    assert_eq!((op.as_str(), &said["streams"]), ("streams", &json!([])));
}

#[test]
fn what_another_copy_of_the_app_published_is_handed_over_at_once() {
    let rig = rig(&["weather/reading"]);
    held(&rig.store.0).push(event("weather/reading", 1));
    rig.streams.sync().unwrap();
    rig.next();
    rig.next();
    // It says that it did, not what.
    held(&rig.store.0).push(event("weather/reading", 2));
    rig.publish.send(News::Elsewhere).unwrap();
    let (op, told) = rig.next();
    assert_eq!((op.as_str(), &told["seq"]), ("stream", &json!(2)));
    // A stream that is new is named.
    held(&rig.store.0).push(event("other/news", 1));
    rig.publish.send(News::Elsewhere).unwrap();
    let (op, said) = rig.next();
    assert_eq!(op, "streams");
    assert!(said["streams"].to_string().contains("other/news"));
}

/// The stream may be quiet for days after it, and a check looks but once.
#[test]
fn what_could_not_be_handed_over_is_tried_again_without_news() {
    let rig = rig(&["weather/reading"]);
    held(&rig.store.0).push(event("weather/reading", 1));
    rig.streams.sync().unwrap();
    rig.next();
    rig.next();
    rig.store.fails(true);
    rig.event("weather/reading", 2);
    // It tried, and more than once.
    assert_eq!(rig.next().0, "streams");
    assert_eq!(rig.next().0, "streams");
    rig.store.fails(false);
    let told = std::iter::from_fn(|| Some(rig.next())).find(|(op, _)| op == "stream");
    assert_eq!(told.unwrap().1["seq"], 2);
    // Then it rests.
    assert!(rig.told.recv_timeout(Duration::from_secs(3)).is_err());

    // As with the first look, when nothing is known of the service yet.
    rig.store.fails(true);
    assert!(rig.streams.sync().is_err());
    rig.next();
    rig.store.fails(false);
    let told = std::iter::from_fn(|| Some(rig.next())).find(|(op, _)| op == "stream");
    assert_eq!(told.unwrap().1["seq"], 2);
}

#[test]
fn nothing_is_tried_again_once_schedules_are_off() {
    let rig = rig(&["weather/reading"]);
    held(&rig.store.0).push(event("weather/reading", 1));
    rig.store.fails(true);
    rig.on.store(false, Ordering::Release);
    assert!(rig.streams.sync().is_err());
    rig.next();
    assert!(rig.told.recv_timeout(Duration::from_secs(3)).is_err());
}
