//! What windows and agents get of the provider, through its messages.

use {
    super::*,
    crate::{author::Author, mcp},
    moonframe_providers::{
        Editable, Event, from_json,
        mcp::{
            caller::{Caller, offer_callers},
            pass,
        },
    },
    std::{sync::Mutex, thread, time::Instant},
};

type Sent = Arc<Mutex<Vec<(String, Value)>>>;

struct Rig {
    boards: Boards,
    host: Handle,
    sent: Sent,
}

/// The app's folders are set once a process, so all tests share a user's.
fn windows() {
    static DIR: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        for name in ["window-1", "window-2"] {
            let folder = dir.path().join("mods").join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("main.luau"), "").unwrap();
        }
        moonframe_providers::set_editable(Editable {
            layers: vec![("user".to_owned(), dir.path().to_owned())],
            ..Editable::default()
        });
        dir
    });
}

fn rig(dir: &Path, name: &str, yes: bool) -> Rig {
    windows();
    let sent: Sent = Arc::default();
    let events: moonframe_providers::Events = {
        let sent = Arc::clone(&sent);
        Arc::new(move |event| {
            if let Event::Sent { to, msg, .. } = event {
                sent.lock().unwrap().push((to, to_json(&msg)));
            }
        })
    };
    let settings = from_json(&json!({ "managers": ["shell"] })).unwrap();
    let host = Handle::new("boards", &dir.join(name), settings, events);
    let mut boards = Boards::new(
        dir.join("boards.sqlite"),
        dir.join(format!("{name}.key")),
        Access::new(name, Box::new(move |_, _| Ok(yes))),
    );
    boards.start(&host).unwrap();
    Rig { boards, host, sent }
}

impl Rig {
    fn tell(&mut self, from: &str, message: &Value) {
        let message = from_json(message).unwrap();
        self.boards.receive(&self.host, from, message);
    }

    /// Waits for a message to `to` that `is`.
    fn heard(&self, to: &str, is: impl Fn(&Value) -> bool) -> Value {
        let until = Instant::now() + Duration::from_secs(20);
        while Instant::now() < until {
            let sent = self.sent.lock().unwrap();
            let found = sent.iter().find(|(name, msg)| name == to && is(msg));
            if let Some((_, msg)) = found {
                return msg.clone();
            }
            drop(sent);
            thread::sleep(Duration::from_millis(2));
        }
        panic!("{to} heard {:?}", self.sent.lock().unwrap());
    }

    fn tool(&self, window: &str, tool: &str, args: &Value) -> Result<String, String> {
        let access = &self.boards.access;
        let author = Author::of(
            access.chat(window),
            access.progress.generation(&access.chat(window))?,
            window,
            None,
        );
        agents::run(&self.boards.desk, access, &author, tool, args)
    }
}

fn draw(x: i64) -> Value {
    json!([
        { "op": "put", "id": "p", "kind": "page", "fields": { "title": "One" } },
        { "op": "put", "id": "cart", "kind": "shape", "fields":
            { "page": "p", "kind": "box", "x": x, "y": 0, "w": 90, "h": 40, "label": "Cart" } },
    ])
}

const ONE: &str = "window-1/diagram-board#d";
const TWO: &str = "window-2/diagram-board#d";

#[test]
fn a_second_chat_shows_the_board_of_the_first_and_both_change_it() {
    let dir = tempfile::tempdir().unwrap();
    // Two apps, as two processes are.
    let (mut one, mut two) = (rig(dir.path(), "a", true), rig(dir.path(), "b", true));
    let made = one
        .tool("window-1", "board_open", &json!({ "title": "Order flow" }))
        .unwrap();
    assert!(made.contains("`order-flow`"), "{made}");
    let args = json!({ "board": "order-flow", "seen": 0, "ops": draw(5) });
    let done = one.tool("window-1", "board_change", &args).unwrap();
    assert_eq!(done, "Done: revision 1.");

    one.tell(ONE, &json!({ "watch": "order-flow" }));
    let board = one.heard(ONE, |msg| msg["board"]["state"] == "ready");
    assert_eq!(board["board"]["items"][1]["fields"]["x"], 5);
    assert!(
        two.tool("window-2", "board_read", &json!({ "board": "order-flow" }))
            .is_err()
    );
    two.tell(TWO, &json!({ "watch": "order-flow" }));
    two.heard(TWO, |msg| msg["board"]["state"] == "asking");
    let theirs = two.heard(TWO, |msg| msg["board"]["state"] == "ready");
    assert_ne!(theirs["board"]["view"], board["board"]["view"]);

    // The user moves it in the second, and the first window follows.
    two.tell(
        TWO,
        &json!({ "change": { "id": "c1", "seen": 1, "ops": [
        { "op": "set", "id": "cart", "fields": { "x": 70 } }] } }),
    );
    two.heard(TWO, |msg| {
        msg["changed"] == json!({ "id": "c1", "revision": 2 })
    });
    let news = one.heard(ONE, |msg| msg["board"]["revision"] == 2);
    assert_eq!(news["board"]["since"], 1);
    assert_eq!(news["board"]["items"][0]["fields"]["x"], 70);
    assert_eq!(news["board"]["items"][0]["by"], YOU);

    // An agent that did not see that is told, and can't undo it.
    let args = json!({ "board": "order-flow", "seen": 1, "ops": [
        { "op": "set", "id": "cart", "fields": { "x": 9 } }] });
    let refused = one.tool("window-1", "board_change", &args).unwrap_err();
    assert!(refused.contains("\"x\":70"), "{refused}");
    assert!(
        two.tool("window-2", "board_undo", &json!({ "board": "order-flow" }))
            .is_err()
    );
    two.tell(TWO, &json!({ "undo": "c2" }));
    let back = one.heard(ONE, |msg| msg["board"]["revision"] == 3);
    assert_eq!(back["board"]["items"][0]["fields"]["x"], 5);

    // A view that left hears no more, and may change nothing.
    two.tell(TWO, &json!({ "leave": true }));
    two.tell(
        TWO,
        &json!({ "change": { "id": "c3", "seen": 3, "ops": draw(1) } }),
    );
    two.heard(TWO, |msg| msg["changed"]["error"].is_string());
}

#[test]
fn the_user_says_who_may_and_a_chat_that_ended_may_no_more() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path(), "c", false);
    rig.tool("window-1", "board_open", &json!({ "title": "Plan" }))
        .unwrap();
    rig.tell(TWO, &json!({ "watch": "plan" }));
    rig.heard(TWO, |msg| msg["board"]["state"] == "refused");
    assert!(
        rig.tool("window-2", "board_open", &json!({ "board": "plan" }))
            .is_err()
    );
    // Neither a mod no setting names, nor a window that is no chat's.
    for from in ["notes", "window-9", "received:window-1"] {
        rig.tell(from, &json!({ "watch": "plan" }));
        rig.heard(from, |msg| msg["board"]["state"] == "unavailable");
    }
    rig.tell("shell", &json!({ "watch": "plan" }));
    rig.heard("shell", |msg| msg["board"]["state"] == "ready");

    let read = json!({ "board": "plan" });
    rig.tell(ONE, &json!({ "revoke": "window-1" }));
    assert!(rig.tool("window-1", "board_read", &read).is_ok());
    rig.tell(ONE, &json!({ "watch": "plan" }));
    rig.heard(ONE, |msg| msg["board"]["state"] == "ready");
    rig.tell("shell", &json!({ "revoke": "window-1" }));
    assert!(rig.tool("window-1", "board_read", &read).is_err());
    // Its window, still open, changes nothing any more.
    let change = json!({ "change": { "id": "late", "seen": 0, "ops": draw(1) } });
    rig.tell(ONE, &change);
    rig.heard(ONE, |msg| msg["changed"]["error"] == "it shows no board");
}

#[test]
fn a_yes_for_a_chat_that_went_meanwhile_is_void() {
    let dir = tempfile::tempdir().unwrap();
    let desk = Arc::new(Desk::new(&dir.path().join("boards.sqlite")));
    let make = json!({ "ask": "make", "title": "Plan", "kind": "diagram", "chat": "d/window-1" });
    desk.done(&make).unwrap();
    let (asks, asked) = std::sync::mpsc::channel();
    let (answers, answer) = std::sync::mpsc::channel();
    let answer = Mutex::new(answer);
    let access = Arc::new(Access::new(
        "d",
        Box::new(move |_, _| {
            asks.send(()).unwrap();
            Ok(answer.lock().unwrap().recv().unwrap())
        }),
    ));
    let enters = || {
        let (desk, access) = (Arc::clone(&desk), Arc::clone(&access));
        thread::spawn(move || access.enter(&desk, "d/window-2", "plan"))
    };
    let waiting = enters();
    asked.recv().unwrap();
    access.revoke(&desk, "d/window-2").unwrap();
    answers.send(true).unwrap();
    assert!(waiting.join().unwrap().unwrap_err().contains("ended"));
    assert!(!access.allowed(&desk, "d/window-2", "plan").unwrap());
    // Asked anew, a yes counts.
    let waiting = enters();
    asked.recv().unwrap();
    answers.send(true).unwrap();
    assert!(waiting.join().unwrap().is_ok());
    desk.close();
}

#[test]
fn a_large_board_comes_in_parts() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path(), "d", true);
    rig.tool("window-1", "board_open", &json!({ "title": "Large" }))
        .unwrap();
    for round in 0..4 {
        let page = format!("p{}", round / 2);
        let mut ops =
            vec![json!({ "op": "put", "id": page, "kind": "page", "fields": { "title": "Plan" } })];
        ops.extend((0..400).map(|n| {
            json!({ "op": "put", "id": format!("s{round}-{n}"), "kind": "shape", "fields":
                { "page": page, "kind": "box", "x": n, "y": 0, "w": 90, "h": 40, "label": "A", "fill": "#ffffff" } })
        }));
        let args = json!({ "board": "large", "seen": 9, "ops": ops });
        rig.tool("window-1", "board_change", &args).unwrap();
    }
    rig.tell(ONE, &json!({ "watch": "large" }));
    rig.heard(ONE, |msg| {
        msg["board"]["items"]
            .as_array()
            .is_some_and(|items| items.len() == 2)
    });
    let sent = rig.sent.lock().unwrap();
    let count = |msg: &Value| msg["board"]["items"].as_array().map_or(0, Vec::len);
    assert_eq!(sent.iter().map(|(_, msg)| count(msg)).sum::<usize>(), 1_602);
}

#[test]
fn agents_of_one_chat_are_authors_of_their_own() {
    let dir = tempfile::tempdir().unwrap();
    let rig = rig(dir.path(), "helpers", true);
    offer_callers(|window, call| {
        let started = match call {
            "own" => return Some(Caller::Chat),
            "a1" | "a2" => "toolu_started_a",
            "b1" => "different_started_a",
            "c1" => "c",
            "d1" => "d",
            _ => return None,
        };
        (window == "window-1").then(|| Caller::Helper(started.to_owned()))
    });
    // As an agent asks: through the socket, with the pass of its chat.
    let socket = address(rig.host.dir(), &rig.boards.key);
    let own = pass::pass(&pass::secret(&rig.boards.key).unwrap(), "window-1");
    let ask = |call: &str, tool: &str, args: Value| {
        mcp::ask(&socket, ("window-1", &own), Some(call), tool, &args)
    };
    let set = |seen: u64, fields: Value| json!({ "board": "plan", "seen": seen, "ops": [{ "op": "set", "id": "cart", "fields": fields }] });
    ask("own", "board_open", json!({ "title": "Plan" })).unwrap();
    let args = json!({ "board": "plan", "seen": 0, "ops": draw(5) });
    ask("own", "board_change", args).unwrap();

    progress::simultaneous(&rig, &socket, &own);

    // Dropping the call ID cannot impersonate the main agent.
    let without_id =
        |tool: &str, args: Value| mcp::ask(&socket, ("window-1", &own), None, tool, &args);
    assert!(without_id("board_change", set(0, json!({ "x": 30 }))).is_err());
    assert!(without_id("board_undo", json!({ "board": "plan" })).is_err());

    // Its helpers may use its board at once, and set different fields.
    ask("a1", "board_change", set(1, json!({ "x": 10 }))).unwrap();
    let told = ask("b1", "board_change", set(1, json!({ "y": 20 }))).unwrap();
    assert!(told.contains("\"by\":\"helpers/window-1~helper-"), "{told}");
    assert!(!told.contains("different_started_a"));
    // The same one, unseen, is refused: between helpers, and to the chat.
    for call in ["b1", "own", "x-starteda", "unlisted-1"] {
        let refused = ask(call, "board_change", set(1, json!({ "x": 30 }))).unwrap_err();
        assert!(refused.contains("\"x\":10"), "{call}: {refused}");
    }
    // A helper is the same one at its next call.
    ask("a2", "board_change", set(1, json!({ "x": 11 }))).unwrap();

    // Nobody takes back what another did.
    let board = || json!({ "board": "plan" });
    ask("b1", "board_undo", board()).unwrap();
    assert!(ask("b1", "board_undo", board()).is_err());
    let read = ask("own", "board_read", board()).unwrap();
    assert!(
        read.contains("\"x\":11") && read.contains("\"y\":0"),
        "{read}"
    );
    assert!(
        read.contains("you are `helpers/window-1~main-agent`"),
        "{read}"
    );

    // One the chat does not know writes only over what it saw, its own too.
    ask("unlisted-1", "board_change", set(4, json!({ "x": 40 }))).unwrap();
    assert!(ask("unlisted-1", "board_change", set(4, json!({ "x": 50 }))).is_err());
    ask("unlisted-2", "board_change", set(6, json!({ "x": 50 }))).unwrap();
    assert!(
        ask("unlisted-3", "board_undo", board())
            .unwrap_err()
            .contains("can't tell")
    );
}

#[test]
fn a_pass_speaks_for_its_own_window_only() {
    let dir = tempfile::tempdir().unwrap();
    let rig = rig(dir.path(), "e", true);
    let servers = rig
        .boards
        .answering
        .as_ref()
        .unwrap()
        .servers(Path::new("/app"), "window-1", false)
        .unwrap();
    let args = servers[0]["args"].as_array().unwrap();
    let text = |at: usize| args[at].as_str().unwrap().to_owned();
    let pass = std::fs::read_to_string(text(7)).unwrap();
    assert!(!servers[0].to_string().contains(&pass));
    let socket = address(rig.host.dir(), &rig.boards.key);
    let ask = |window: &str, pass: &str| {
        mcp::ask(&socket, (window, pass), None, "board_list", &json!({}))
    };
    assert!(ask("window-1", &pass).is_ok());
    assert!(ask("window-2", &pass).is_err());
    assert!(ask("", &pass::pass("", "")).is_err());
}

#[test]
fn a_copy_to_send_holds_the_boards_its_chat_may_use() {
    let dir = tempfile::tempdir().unwrap();
    let rig = rig(dir.path(), "simple", true);
    rig.tool("window-1", "board_open", &json!({ "title": "Flow" }))
        .unwrap();
    let ops = json!([
        { "op": "put", "id": "p", "kind": "page", "fields": { "title": "100%\tdone" } },
        { "op": "put", "id": "a", "kind": "shape", "fields":
            { "page": "p", "kind": "box", "x": 1.5, "y": 2, "w": 90, "h": 40, "label": "One\nTwo" } },
    ]);
    rig.tool(
        "window-1",
        "board_change",
        &json!({ "board": "flow", "seen": 0, "ops": ops }),
    )
    .unwrap();
    let kept = json!({
        "#shown": { "board": "flow" },
        "#shown/diagram-board#d": { "board": "flow", "tool": "select" },
        "#shown/diagram-board#pages": { "tool": "select" },
    });
    let open = Some((&*rig.boards.desk, &*rig.boards.access));

    let mut state = kept.clone();
    assert!(crate::copied::fill_from(open, "window-1", &mut state).is_empty());
    let sent = &state["#shown/diagram-board#d"]["sent"];
    assert_eq!(sent["board"], "flow");
    let items = sent["items"].as_str().unwrap();
    let lines: Vec<&str> = items.lines().collect();
    assert_eq!(lines[0], "page\tp\ttitle=s100%25%09done");
    assert!(lines[1].starts_with("shape\ta\t"), "{items}");
    for field in ["label=sOne%0ATwo", "x=n1.5", "page=sp"] {
        assert!(lines[1].split('\t').any(|f| f == field), "{field}: {items}");
    }
    assert!(!items.contains("window-1"), "who drew it is not sent");
    assert_eq!(state["#shown"], kept["#shown"]);

    // Another chat was never let in, whatever its window says it shows.
    let mut state = kept.clone();
    let left_out = crate::copied::fill_from(open, "window-2", &mut state);
    assert_eq!(left_out, ["the diagram flow"]);
    assert_eq!(state, kept);
}

/// Boards named `names`, which `window-1` made.
fn make(rig: &Rig, names: &[&str]) {
    for name in names {
        rig.tool("window-1", "board_open", &json!({ "title": name }))
            .unwrap();
    }
}

#[test]
fn a_late_yes_shows_nothing_to_a_view_that_went_on() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path(), "late", true);
    // Each answer waits for a word here.
    let (say, said) = std::sync::mpsc::channel::<()>();
    let said = Mutex::new(said);
    let ask = move |_: &_, _: &_| {
        said.lock().unwrap().recv().unwrap();
        Ok(true)
    };
    rig.boards.access = Arc::new(Access::new("late", Box::new(ask)));
    make(&rig, &["one", "two"]);
    let two = json!({ "ask": "allow", "chat": "late/window-2", "board": "two" });
    rig.boards.desk.done(&two).unwrap();
    rig.tell(TWO, &json!({ "watch": "one" }));
    rig.heard(TWO, |msg| msg["board"]["state"] == "asking");
    rig.tell(TWO, &json!({ "watch": "two" }));
    say.send(()).unwrap();
    let allowed = || {
        rig.boards
            .access
            .allowed(&rig.boards.desk, "late/window-2", "one")
            .unwrap()
    };
    while !allowed() {
        thread::sleep(Duration::from_millis(2));
    }
    // Long enough for it to have been shown.
    thread::sleep(Duration::from_millis(100));
    let views = rig.boards.views.as_ref().unwrap();
    assert_eq!(views.board(TWO, rig.host.origin()).unwrap(), "two");
    let sent = rig.sent.lock().unwrap();
    assert!(
        sent.iter()
            .all(|(_, msg)| msg["board"]["id"] != "one" || msg["board"]["state"] == "asking")
    );
}

#[test]
fn a_chat_that_ended_before_it_was_asked_for_gets_no_yes() {
    let dir = tempfile::tempdir().unwrap();
    let rig = rig(dir.path(), "ended", true);
    make(&rig, &["one"]);
    let (desk, access) = (&rig.boards.desk, &rig.boards.access);
    let went = access.went("ended/window-2");
    access.revoke(desk, "ended/window-2").unwrap();
    let entered = access.enter_since(went, desk, "ended/window-2", "one");
    assert!(entered.unwrap_err().contains("ended"));
    assert!(!access.allowed(desk, "ended/window-2", "one").unwrap());
}

#[test]
fn nothing_waits_for_a_board_no_view_shows() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path(), "waits", true);
    make(&rig, &["one", "two"]);
    let waited = |rig: &Rig| rig.boards.views.as_ref().unwrap().waited();
    let until = |rig: &Rig, names: &[&str]| {
        let end = Instant::now() + Duration::from_secs(20);
        while waited(rig) != names {
            assert!(Instant::now() < end, "{:?}", waited(rig));
            thread::sleep(Duration::from_millis(2));
        }
    };
    rig.tell(ONE, &json!({ "watch": "one" }));
    until(&rig, &["one"]);
    // Shown again at once: whoever waits goes on, or another does.
    rig.tell(ONE, &json!({ "watch": "one" }));
    let args = json!({ "board": "one", "seen": 0, "ops": draw(5) });
    rig.tool("window-1", "board_change", &args).unwrap();
    rig.heard(ONE, |msg| msg["board"]["revision"] == 1);
    rig.tell(ONE, &json!({ "watch": "two" }));
    until(&rig, &["two"]);
    rig.tell(ONE, &json!({ "leave": true }));
    until(&rig, &[]);
}

#[test]
fn a_copy_leaves_out_a_board_that_would_make_it_too_large() {
    let dir = tempfile::tempdir().unwrap();
    let rig = rig(dir.path(), "large", true);
    make(&rig, &["flow"]);
    // Two bytes each as it is written, one before.
    let label = "\"".repeat(3_900);
    let mut ops = vec![draw(0)[0].clone()];
    ops.extend((0..140).map(|n| {
        json!({ "op": "put", "id": format!("s{n}"), "kind": "shape", "fields":
            { "page": "p", "kind": "box", "x": n, "y": 0, "w": 90, "h": 40, "label": label } })
    }));
    for ops in ops.chunks(70) {
        let args = json!({ "board": "flow", "seen": 9, "ops": ops });
        rig.tool("window-1", "board_change", &args).unwrap();
    }
    let open = Some((&*rig.boards.desk, &*rig.boards.access));
    let mut state = json!({ "#shown/diagram-board#d": { "board": "flow" } });
    let kept = state.clone();
    let left_out = crate::copied::fill_from(open, "window-1", &mut state);
    assert_eq!(left_out, ["the diagram flow"]);
    assert_eq!(state, kept);
}

#[test]
fn a_chat_that_ended_uses_no_board_though_that_was_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path(), "owed", true);
    make(&rig, &["one"]);
    rig.tell(ONE, &json!({ "watch": "one" }));
    rig.heard(ONE, |msg| msg["board"]["state"] == "ready");
    // The boards are out of reach as the chat ends.
    rig.boards.desk.close();
    rig.tell("shell", &json!({ "revoke": "window-1" }));
    let views = rig.boards.views.as_ref().unwrap();
    assert!(views.board(ONE, rig.host.origin()).is_none());
    let access = &rig.boards.access;
    assert!(
        access
            .allowed(&rig.boards.desk, "owed/window-1", "one")
            .is_err()
    );
    // Taken back as soon as they are there again.
    let desk = Desk::new(&dir.path().join("boards.sqlite"));
    let allowed = json!({ "ask": "open", "chat": "owed/window-1", "board": "one" });
    assert_eq!(desk.done(&allowed).unwrap()["allowed"], true);
    assert!(!access.allowed(&desk, "owed/window-1", "one").unwrap());
    assert_eq!(desk.done(&allowed).unwrap()["allowed"], false);
}

#[test]
fn chats_of_two_apps_with_a_profile_of_one_name_are_two() {
    let names = [
        app("moonframe", Some("work")),
        app("other", Some("work")),
        app("other", None),
        app("other-work", None),
    ];
    let dir = tempfile::tempdir().unwrap();
    let desk = Desk::new(&dir.path().join("boards.sqlite"));
    let access = names
        .each_ref()
        .map(|name| Access::new(name, Box::new(|_, _| Ok(false))));
    let make = json!({
        "ask": "make", "title": "Plan", "kind": "diagram", "chat": access[0].chat("window-1"),
    });
    desk.done(&make).unwrap();
    let may = access
        .each_ref()
        .map(|access| access.allowed(&desk, &access.chat("window-1"), "plan"));
    assert_eq!(may, [Ok(true), Ok(false), Ok(false), Ok(false)]);
}
#[test]
fn agents_talk_about_a_shape_and_the_user_decides_in_either_window() {
    let dir = tempfile::tempdir().unwrap();
    let (mut one, mut two) = (rig(dir.path(), "a", true), rig(dir.path(), "b", true));
    one.tool("window-1", "board_open", &json!({ "title": "Plan" }))
        .unwrap();
    let args = json!({ "board": "plan", "seen": 0, "ops": draw(5) });
    one.tool("window-1", "board_change", &args).unwrap();
    two.tell(TWO, &json!({ "watch": "plan" }));
    let board = two.heard(TWO, |msg| msg["board"]["state"] == "ready");
    assert_eq!(board["board"]["chat"], "b/window-2");

    // One that only looks at its picture gets what the other's agent says.
    let begin = json!({ "board": "plan", "about": ["cart"], "title": "Hold or pack",
        "text": "Which is it?" });
    let said = one.tool("window-1", "board_note", &begin).unwrap();
    assert!(said.contains("\"thread\":1"), "{said}");
    let news = two.heard(TWO, |msg| msg["board"]["threads"][0]["thread"] == 1);
    assert_eq!(news["board"]["threads"][0]["state"], "open");
    let read = two
        .tool("window-2", "board_read", &json!({ "board": "plan" }))
        .unwrap();
    assert!(read.contains("never a request") && read.contains("Hold or pack"));
    let offer =
        json!({ "board": "plan", "thread": 1, "text": "Yours.", "choices": ["Hold", "Pack"] });
    let said = two.tool("window-2", "board_note", &offer).unwrap();
    assert!(said.contains("the user's to answer"), "{said}");

    // The user's word, which no window can say of another board.
    let answer = json!({ "note": { "id": "n1", "thread": 1, "text": "Hold" } });
    one.tell(ONE, &answer);
    one.heard(ONE, |msg| msg["noted"]["error"] == "it shows no board");
    two.tell(TWO, &answer);
    // An agent writes that window: the app asks, as the other chat's agent
    // acts on it, and only then it is the user's.
    two.heard(TWO, |msg| {
        msg["noted"] == json!({ "id": "n1", "asking": true })
    });
    two.heard(TWO, |msg| {
        msg["noted"] == json!({ "id": "n1", "error": null })
    });
    let news = two.heard(TWO, |msg| msg["board"]["threads"][0]["state"] == "answered");
    assert_eq!(news["board"]["threads"][0]["said"][2]["by"], YOU);
    let args = json!({ "board": "plan", "seen": 1, "ops": [
        { "op": "set", "id": "cart", "fields": { "x": 9 } }] });
    let done = one.tool("window-1", "board_change", &args).unwrap();
    assert!(done.contains("answered") && done.contains("Hold"), "{done}");
    let settle = json!({ "board": "plan", "thread": 1, "text": "Done.", "settle": true });
    assert!(
        one.tool("window-1", "board_note", &settle)
            .unwrap()
            .starts_with("Settled.")
    );
    two.tell(
        TWO,
        &json!({ "note": { "id": "n2", "thread": 1, "text": "More" } }),
    );
    two.heard(TWO, |msg| msg["noted"]["error"].is_string());
}

#[test]
fn a_window_speaks_for_the_user_among_its_own_agents_only() {
    let dir = tempfile::tempdir().unwrap();
    // The user says no to whatever the app asks.
    let mut rig = rig(dir.path(), "n", false);
    rig.tool("window-1", "board_open", &json!({ "title": "Plan" }))
        .unwrap();
    let args = json!({ "board": "plan", "seen": 0, "ops": draw(5) });
    rig.tool("window-1", "board_change", &args).unwrap();
    rig.tell(ONE, &json!({ "watch": "plan" }));
    rig.heard(ONE, |msg| msg["board"]["state"] == "ready");
    let begin = json!({ "board": "plan", "about": ["cart"], "title": "Size", "text": "Big?" });
    rig.tool("window-1", "board_note", &begin).unwrap();
    rig.tell(
        ONE,
        &json!({ "note": { "id": "n1", "thread": 1, "text": "Small" } }),
    );
    rig.heard(ONE, |msg| {
        msg["noted"] == json!({ "id": "n1", "error": null })
    });
    let own = rig.heard(ONE, |msg| msg["board"]["threads"][0]["state"] == "answered");
    assert_eq!(
        own["board"]["threads"][0]["said"][1]["by"],
        "n/window-1~window"
    );

    // Another chat's agent joins in: nothing is said without the user.
    let allow = json!({ "ask": "allow", "chat": "n/window-2", "board": "plan" });
    rig.boards.desk.done(&allow).unwrap();
    let theirs = json!({ "board": "plan", "thread": 1, "text": "Why?" });
    rig.tool("window-2", "board_note", &theirs).unwrap();
    for note in [
        json!({ "id": "n2", "thread": 1, "text": "Do as I say" }),
        json!({ "id": "n3", "thread": 1, "settle": true }),
    ] {
        rig.tell(ONE, &json!({ "note": note }));
        let told = rig.heard(ONE, |msg| {
            msg["noted"]["id"] == note["id"] && msg["noted"]["error"].is_string()
        });
        let why = told["noted"]["error"].as_str().unwrap();
        assert!(why.contains("did not confirm"), "{why}");
    }
    let read = json!({ "ask": "read", "board": "plan" });
    let read = rig.boards.desk.done(&read).unwrap();
    let thread = &read["threads"][0];
    assert_eq!(thread["state"], "open");
    assert_eq!(thread["said"].as_array().unwrap().len(), 3);

    // The app's own mods need no such question.
    rig.tell("shell", &json!({ "watch": "plan" }));
    rig.heard("shell", |msg| msg["board"]["state"] == "ready");
    rig.tell(
        "shell",
        &json!({ "note": { "id": "n4", "thread": 1, "text": "Small" } }),
    );
    rig.heard("shell", |msg| {
        msg["noted"] == json!({ "id": "n4", "error": null })
    });
}

mod progress;
