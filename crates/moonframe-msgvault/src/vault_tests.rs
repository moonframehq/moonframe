use {
    super::*,
    crate::{archive::Found, sample::Sample},
    chrono::Datelike,
    moonframe_providers::Event,
    std::sync::mpsc,
};

struct Set {
    vault: Arc<Vault>,
    heard: mpsc::Receiver<(String, Value)>,
    asked: Arc<Mutex<Vec<bool>>>,
    dir: tempfile::TempDir,
}

/// A vault whose user gives `answers`, the last first.
fn set(archive: Box<dyn Archive>, answers: &[bool]) -> Set {
    let dir = tempfile::tempdir().unwrap();
    let kept = Kept::read(dir.path().join("msgvault.json"));
    again(archive, answers, kept, dir)
}

fn again(archive: Box<dyn Archive>, answers: &[bool], kept: Kept, dir: tempfile::TempDir) -> Set {
    let (tell, heard) = mpsc::channel();
    let events = Arc::new(move |event: Event| {
        if let Event::Sent { to, msg, .. } = event {
            let _ = tell.send((to, moonframe_providers::to_json(&msg)));
        }
    });
    let host = Handle::new("msgvault", dir.path(), Data::Nil, events);
    let asked = Arc::new(Mutex::new(answers.to_vec()));
    let left = Arc::clone(&asked);
    let vault = Vault::new(
        archive,
        host,
        kept,
        (dir.path().join("downloads"), dir.path().join("opened")),
        Box::new(move |_| {
            let answer = left.lock().unwrap().pop();
            answer.ok_or_else(|| "nobody was to be asked".to_owned())
        }),
        Box::new(|| {}),
        Box::new(|| {}),
    );
    Set {
        vault,
        heard,
        asked,
        dir,
    }
}

impl Set {
    /// What the views heard so far, each with who did.
    fn heard(&self) -> Vec<(String, Value)> {
        self.heard.try_iter().collect()
    }

    /// The next that has `key`, from a thread of the vault's.
    fn next(&self, key: &str) -> Value {
        loop {
            let (_, told) = self.heard.recv_timeout(Duration::from_secs(10)).unwrap();
            if let Some(told) = told.get(key) {
                return told.clone();
            }
        }
    }
}

const WINDOW: &str = "window-1";

fn watch(set: &Set, from: &str, window: &str) {
    set.vault.watch(from, set.vault.host.origin(), window);
}

#[test]
fn a_view_follows_a_search_through_the_years() {
    // The sample's mail starts in 2008, and a search reads up to this year.
    let this_year = i64::from(Local::now().year());
    let count = this_year - 2008 + 1;
    let set = set(Box::new(Sample), &[true]);
    watch(&set, "window-1/listing#mail", WINDOW);
    let told = set.vault.search(WINDOW, "lave-linge", false).unwrap();
    assert!(
        told.contains("Darty") && told.contains(&format!("in {count} years")),
        "{told}"
    );
    let heard: Vec<Value> = set
        .heard()
        .into_iter()
        .filter_map(|(_, told)| told.get("listing").cloned())
        .collect();
    let states: Vec<&str> = heard
        .iter()
        .filter_map(|mail| mail["state"].as_str())
        .collect();
    assert_eq!(states[..2], ["empty", "asking"]);
    let ready: Vec<&Value> = heard
        .iter()
        .filter(|mail| mail["state"] == "ready")
        .collect();
    // The years come one by one, the newest first.
    let read: Vec<i64> = ready
        .iter()
        .filter_map(|mail| mail["searches"][0]["reading"].as_i64())
        .collect();
    assert!(read.is_sorted_by(|a, b| a >= b));
    assert_eq!((read.first(), read.last()), (Some(&this_year), Some(&2008)));
    // Each message once, though every message tells of the search.
    let ids: Vec<i64> = ready
        .iter()
        .flat_map(|mail| mail["rows"].as_array().unwrap())
        .filter_map(|row| row["id"].as_i64())
        .collect();
    let last = ready.last().unwrap();
    assert_eq!(last["searches"][0]["state"], "done");
    assert_eq!(last["searches"][0]["found"], ids.len());
    let mut once = ids.clone();
    once.sort_unstable();
    once.dedup();
    assert_eq!(once.len(), ids.len());
}

#[test]
fn a_no_stands_and_shows_nothing() {
    let set = set(Box::new(Sample), &[true, false]);
    watch(&set, "window-1", WINDOW);
    assert!(
        set.vault
            .search(WINDOW, "a", false)
            .unwrap_err()
            .contains("said no")
    );
    // Not asked again right away.
    assert!(set.vault.search(WINDOW, "a", false).is_err());
    assert!(set.vault.message(1).is_err());
    assert_eq!(set.asked.lock().unwrap().len(), 1);
    assert_eq!(set.heard().last().unwrap().1["listing"]["state"], "refused");
}

#[test]
fn turned_off_everything_found_goes() {
    let set = set(Box::new(Sample), &[true]);
    set.vault.search(WINDOW, "lave-linge", false).unwrap();
    watch(&set, "window-1", WINDOW);
    assert_eq!(set.heard().last().unwrap().1["listing"]["state"], "ready");
    set.vault.allow(false, false).unwrap();
    let heard = set.heard();
    let off = &heard.last().unwrap().1["listing"];
    assert_eq!((&off["state"], off.get("rows")), (&json!("off"), None));
    let told = set.vault.search(WINDOW, "lave-linge", false);
    assert!(told.unwrap_err().contains("turned this off"));
    set.vault
        .open("window-1", set.vault.host.origin(), WINDOW, 1);
    assert!(set.next("message")["error"].is_string());
}

#[test]
fn a_window_reads_only_what_its_chat_found() {
    let set = set(Box::new(Sample), &[true]);
    set.vault
        .search(WINDOW, "from:darty lave-linge has:attachment", false)
        .unwrap();
    let id = set.vault.lock().boards[WINDOW].found(0, 1)[0].id;
    let origin = set.vault.host.origin();
    for (window, listed) in [(WINDOW, true), ("window-2", false)] {
        set.vault.open(window, origin, window, id);
        assert_eq!(set.next("message")["error"].is_null(), listed);
    }
    set.vault.open(WINDOW, origin, WINDOW, 1);
    assert!(set.next("message")["error"].is_string(), "one not found");
    // Its file goes to the downloads.
    set.vault.file(WINDOW, origin, WINDOW, (id, 1), false);
    assert_eq!(set.next("file")["name"], "facture-4471.txt");
    assert!(set.dir.path().join("downloads/facture-4471.txt").exists());
    set.vault.file(WINDOW, origin, WINDOW, (id, 2), false);
    assert!(set.next("file")["error"].is_string());
    set.vault
        .file("window-2", origin, "window-2", (id, 1), false);
    assert!(set.next("file")["error"].is_string());
    assert!(set.vault.pick(WINDOW, id).is_ok());
    assert!(set.vault.pick("window-2", id).is_err());
}

#[test]
fn a_chat_finds_its_searches_again() {
    let first = set(Box::new(Sample), &[true]);
    first.vault.search(WINDOW, "lave-linge", false).unwrap();
    let id = first.vault.lock().boards[WINDOW].found(0, 1)[0].id;
    first.vault.pick(WINDOW, id).unwrap();
    let kept = Kept::read(first.dir.path().join("msgvault.json"));
    let next = again(Box::new(Sample), &[], kept, first.dir);
    // Two views of it, which read it once.
    watch(&next, "window-1#shown", WINDOW);
    watch(&next, WINDOW, WINDOW);
    let picked = loop {
        let mail = next.next("listing");
        if !mail["pick"].is_null() {
            break mail;
        }
    };
    assert_eq!(picked["pick"], id);
    assert_eq!(picked["searches"].as_array().unwrap().len(), 1);
    assert_eq!(picked["searches"][0]["state"], "done");
    // Another chat that gets its number does not.
    next.vault.forget(WINDOW);
    assert_eq!(next.heard().last().unwrap().1["listing"]["state"], "empty");
    assert!(next.vault.lock().kept.board(WINDOW).is_none());
}

#[test]
fn a_chat_hears_whether_its_window_shows_the_list() {
    let set = set(Box::new(Sample), &[]);
    let beside = |set: &Set| -> Vec<Value> {
        let heard = set.heard();
        let card = heard.iter().filter(|(to, _)| to == "shell/listing-card#c");
        card.map(|(_, told)| told["listing"]["beside"].clone())
            .collect()
    };
    watch(&set, "shell/listing-card#c", WINDOW);
    assert_eq!(beside(&set), [false]);
    // The mod is loaded, and nothing shows it.
    watch(&set, "window-1/listing#mail", WINDOW);
    assert_eq!(beside(&set), [false]);
    watch(&set, "window-1#shown/listing#mail", WINDOW);
    assert_eq!(beside(&set), [true]);
    let origin = set.vault.host.origin();
    set.vault
        .leave("window-1#shown/listing#mail", origin, WINDOW);
    assert_eq!(beside(&set), [false]);
}

/// One that waits in every search until it is stopped.
struct Slow(mpsc::SyncSender<()>);

impl Archive for Slow {
    fn first_year(&self) -> Option<i32> {
        None
    }

    fn search(&self, _query: &str, stop: &AtomicBool) -> Result<Vec<Found>, String> {
        let _ = self.0.try_send(());
        while !stop.load(Ordering::SeqCst) {
            thread::sleep(Duration::from_millis(1));
        }
        Err("stopped".to_owned())
    }

    fn message(&self, _id: i64) -> Result<Message, String> {
        Err("none".to_owned())
    }

    fn attachment(&self, _hash: &str) -> Result<Vec<u8>, String> {
        Err("none".to_owned())
    }
}

#[test]
fn a_search_stops_and_the_next_one_runs() {
    let (began, begins) = mpsc::sync_channel(1);
    let set = set(Box::new(Slow(began)), &[true]);
    let search = |afresh: bool| {
        let vault = Arc::clone(&set.vault);
        thread::spawn(move || vault.search(WINDOW, "a", afresh))
    };
    for _ in 0..2 {
        let running = search(false);
        begins.recv_timeout(Duration::from_secs(10)).unwrap();
        set.vault.stop(WINDOW);
        assert!(running.join().unwrap().unwrap().contains("stopped it"));
    }
    // A list started afresh ends what ran for the one before.
    let old = search(false);
    begins.recv_timeout(Duration::from_secs(10)).unwrap();
    let new = search(true);
    assert!(old.join().unwrap().is_err());
    set.vault.stop(WINDOW);
    begins.recv_timeout(Duration::from_secs(10)).unwrap();
    set.vault.quit();
    new.join().unwrap().unwrap();
}

#[test]
fn searches_of_an_earlier_run_end_with_their_chat_or_a_stop() {
    for gone in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut kept = Kept::read(dir.path().join("msgvault.json"));
        kept.allowed = true;
        kept.keep(Searched {
            window: WINDOW.to_owned(),
            queries: vec!["a".to_owned(), "b".to_owned()],
            pick: None,
        });
        let (began, begins) = mpsc::sync_channel(1);
        let set = again(Box::new(Slow(began)), &[], kept, dir);
        watch(&set, WINDOW, WINDOW);
        begins.recv_timeout(Duration::from_secs(10)).unwrap();
        if gone {
            set.vault.forget(WINDOW);
        } else {
            set.vault.stop(WINDOW);
        }
        // The second is not searched for.
        assert!(begins.recv_timeout(Duration::from_millis(300)).is_err());
        assert_eq!(set.vault.lock().boards.contains_key(WINDOW), !gone);
        set.vault.quit();
    }
}

/// One whose answers wait until they are let go.
struct Held(mpsc::SyncSender<()>, Mutex<mpsc::Receiver<()>>);

impl Held {
    fn wait(&self) {
        self.0.send(()).unwrap();
        self.1.lock().unwrap().recv().unwrap();
    }
}

impl Archive for Held {
    fn first_year(&self) -> Option<i32> {
        Sample.first_year()
    }

    fn search(&self, query: &str, stop: &AtomicBool) -> Result<Vec<Found>, String> {
        Sample.search(query, stop)
    }

    fn message(&self, id: i64) -> Result<Message, String> {
        self.wait();
        Sample.message(id)
    }

    fn attachment(&self, hash: &str) -> Result<Vec<u8>, String> {
        self.wait();
        Sample.attachment(hash)
    }
}

#[test]
fn what_is_read_as_sharing_ends_is_not_told() {
    let (began, begins) = mpsc::sync_channel(0);
    let (go, goes) = mpsc::channel();
    let set = set(Box::new(Held(began, Mutex::new(goes))), &[true]);
    set.vault
        .search(WINDOW, "from:darty lave-linge has:attachment", false)
        .unwrap();
    let id = set.vault.lock().boards[WINDOW].found(0, 1)[0].id;
    let origin = set.vault.host.origin();
    // Known, so that its file can be asked for.
    set.vault.open(WINDOW, origin, WINDOW, id);
    begins.recv().unwrap();
    go.send(()).unwrap();
    assert!(set.next("message")["error"].is_null());

    let vault = Arc::clone(&set.vault);
    let agent = thread::spawn(move || vault.message(id));
    begins.recv().unwrap();
    set.vault.open(WINDOW, origin, WINDOW, id);
    begins.recv().unwrap();
    set.vault.file(WINDOW, origin, WINDOW, (id, 1), false);
    begins.recv().unwrap();
    set.vault.allow(false, false).unwrap();
    // Turned on again by then, which is no answer to what was asked before.
    set.vault.allow(true, false).unwrap();
    for _ in 0..3 {
        go.send(()).unwrap();
    }
    assert!(agent.join().unwrap().is_err());
    let told: Vec<Value> = (0..2)
        .map(|_| {
            loop {
                let (_, told) = set.heard.recv_timeout(Duration::from_secs(10)).unwrap();
                if let Some(told) = told.get("message").or_else(|| told.get("file")) {
                    break told.clone();
                }
            }
        })
        .collect();
    assert!(
        told.iter().all(|told| told["error"].is_string()),
        "{told:?}"
    );
    assert!(!set.dir.path().join("downloads").exists());
}

#[test]
fn an_open_list_fills_again_once_sharing_is_back() {
    let set = set(Box::new(Sample), &[true]);
    watch(&set, WINDOW, WINDOW);
    set.vault.search(WINDOW, "lave-linge", false).unwrap();
    set.vault.allow(false, false).unwrap();
    assert_eq!(set.heard().last().unwrap().1["listing"]["state"], "off");
    set.vault.allow(true, false).unwrap();
    while set.next("listing")["searches"][0]["state"] != "done" {}
}

#[test]
fn an_agent_waits_for_its_answers() {
    let set = set(Box::new(Sample), &[]);
    let mut busy: Vec<_> = (0..OF_CHAT)
        .map(|_| set.vault.begin(WINDOW).unwrap())
        .collect();
    assert!(set.vault.begin(WINDOW).is_err());
    assert!(set.vault.begin("window-2").is_ok(), "another chat may ask");
    busy.pop();
    assert!(set.vault.begin(WINDOW).is_ok());
}

#[test]
fn a_search_meanwhile_keeps_those_of_an_earlier_run() {
    let dir = tempfile::tempdir().unwrap();
    let mut kept = Kept::read(dir.path().join("msgvault.json"));
    kept.allowed = true;
    kept.keep(Searched {
        window: WINDOW.to_owned(),
        queries: vec!["a".to_owned(), "b".to_owned()],
        pick: Some(3),
    });
    let set = again(Box::new(Sample), &[], kept, dir);
    // None is made again yet, as another chat's are.
    let other = set.vault.again.lock().unwrap();
    watch(&set, WINDOW, WINDOW);
    set.vault.search(WINDOW, "lave-linge", false).unwrap();
    let read = |set: &Set| {
        let kept = Kept::read(set.dir.path().join("msgvault.json"));
        let board = kept.board(WINDOW).unwrap();
        (board.queries.clone(), board.pick)
    };
    assert_eq!(
        read(&set),
        (
            ["lave-linge", "a", "b"].map(str::to_owned).to_vec(),
            Some(3)
        )
    );
    drop(other);
    while set.vault.lock().boards[WINDOW].searches.len() < 3 {
        thread::sleep(Duration::from_millis(5));
    }
    assert!(set.vault.lock().boards[WINDOW].owed.0.is_empty());
}

#[test]
fn a_full_list_is_not_started_over_by_an_earlier_run() {
    let dir = tempfile::tempdir().unwrap();
    let mut kept = Kept::read(dir.path().join("msgvault.json"));
    kept.allowed = true;
    kept.keep(Searched {
        window: WINDOW.to_owned(),
        queries: (0..QUERIES).map(|at| format!("from:nobody{at}")).collect(),
        pick: None,
    });
    let set = again(Box::new(Slow(mpsc::sync_channel(1).0)), &[], kept, dir);
    let other = set.vault.again.lock().unwrap();
    watch(&set, WINDOW, WINDOW);
    let serial = {
        let mut state = set.vault.lock();
        let board = state.boards.get_mut(WINDOW).unwrap();
        for at in 0..QUERIES {
            board.begin(format!("now{at}"), vec![2026]);
        }
        let serial = board.serial;
        state.keep(WINDOW);
        serial
    };
    let read = set.vault.read(WINDOW, "from:nobody9", false, Some(serial));
    assert!(read.is_err());
    drop(other);
    let state = set.vault.lock();
    assert_eq!(state.boards[WINDOW].serial, serial);
    assert_eq!(state.boards[WINDOW].searches.len(), QUERIES);
    assert_eq!(state.kept.board(WINDOW).unwrap().queries.len(), QUERIES);
}
