//! Simple repairs a chat's window that broke with no click: it hands the chat
//! provider the error, asks an agent that can only answer, has the edits tried
//! and says so with Undo.

use {
    super::*,
    crate::{AppLayer, Request, Roots, SHELL},
};

const WINDOW: &str = "window-1#shown";
const MENDER: &str = "shell/window-mender#mender";
const FIXING: &str = "Something broke here. Fixing it";
const TESTING: &str = "Testing the fix";
const FAILED: &str = "This could not be fixed";

/// Fails to draw once told to.
const LIST: &str = r#"return mod {
  tab = { title = "List", icon = "list", props = { chat = "left" } },
  init = function(previous) return previous or { ticked = 0 } end,
  update = function(state, msg) state.ticked = msg.tick; return state end,
  view = function(state) return ui.text(`ticked {state.ticked + 1}`) end,
}"#;

fn map<const N: usize>(fields: [(&'static str, Data); N]) -> Data {
    Data::map(fields)
}

fn id(msg: &Data) -> String {
    match msg.get("id") {
        Some(Data::String(id)) => id.to_string(),
        _ => String::new(),
    }
}

struct App {
    ws: Workspace,
    _user: tempfile::TempDir,
    status: &'static str,
    current: &'static str,
    on: bool,
    /// The provider still looks at what the last turn left.
    busy: bool,
    full: bool,
    /// The hidden chat's status and its answers.
    quiet: Option<(&'static str, Vec<Data>)>,
    /// The ids of what was sent, the latest last.
    ids: Vec<String>,
}

impl App {
    fn new() -> Self {
        Self::with_window(LIST)
    }

    fn with_window(source: &str) -> Self {
        let user = tempfile::tempdir().unwrap();
        write(user.path(), "mods/window-1/main.luau", source);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let layer = AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        };
        let roots = Roots::profile(
            root.join("app"),
            [root.join("examples/projects")],
            Some(layer),
            None,
            user.path().to_owned(),
        );
        let mut app = Self {
            ws: Workspace::open_with(roots, false, Some(Box::new(Memory::default()))),
            _user: user,
            status: "idle",
            current: "v1",
            on: true,
            busy: false,
            full: false,
            quiet: None,
            ids: Vec::new(),
        };
        app.publish();
        let (to, msg) = app
            .ws
            .agent_command(SHELL, "show_chat", Some("1:a"), false)
            .unwrap();
        app.ws.send(&to, &to, msg);
        app.settle();
        app
    }

    fn publish(&mut self) {
        let chat = |id: &'static str, owner: &str, cwd: &'static str, view: Data| {
            map([
                ("id", id.into()),
                ("owner", owner.into()),
                ("cwd", cwd.into()),
                ("status", "live".into()),
                ("view", view),
            ])
        };
        let shown = map([("title", "Runs".into()), ("status", self.status.into())]);
        let mut chats = vec![chat("a", SHELL, "/mods/window-1", shown)];
        if let Some((status, rows)) = &self.quiet {
            let view = map([
                ("status", (*status).into()),
                ("rows", Data::List(rows.clone())),
            ]);
            chats.push(chat("q", SHELL, "/simple/mends", view));
        }
        let window = map([
            ("current", self.current.into()),
            ("count", Data::Integer(2)),
            ("changed", false.into()),
        ]);
        let busy = if self.busy {
            vec!["a".into()]
        } else {
            vec![]
        };
        self.ws.set_host(
            "chat",
            map([
                ("available", true.into()),
                ("default", "claude".into()),
                ("agents", Data::List(vec!["claude".into()])),
                ("cwd", "/mods".into()),
                ("chats", Data::List(chats)),
                ("versions", map([("window-1", window)])),
                ("mends", self.on.into()),
                ("mends_full", self.full.into()),
                ("busy", Data::List(busy)),
            ]),
        );
    }

    /// Answers each `app:window-state` as the app does, and returns what the
    /// chat provider was sent for a repair.
    fn settle(&mut self) -> Vec<Data> {
        let mut sent = Vec::new();
        loop {
            let out = self.ws.take_outbox();
            sent.extend(out.into_iter().map(|(_, _, msg)| msg).filter(|msg| {
                ["mend_look", "mend_try", "close", "prompt"]
                    .iter()
                    .any(|key| msg.get(key).is_some())
                    || id(msg).starts_with("mend-start-")
            }));
            let requests = self.ws.take_requests();
            if requests.is_empty() {
                self.ids.extend(sent.iter().map(id));
                return sent;
            }
            for (from, request) in requests {
                if let Request::WindowState(asked) = request {
                    let answer = self.ws.answer_window_state(&asked, Default::default());
                    self.ws.send(&from, &from, answer);
                }
            }
        }
    }

    fn breaks(&mut self) -> Vec<Data> {
        self.ws
            .send(WINDOW, WINDOW, map([("tick", "three".into())]));
        self.settle()
    }

    /// The latest id sent of those named `to`.
    fn sent_as(&self, to: &str) -> String {
        let named = self.ids.iter().rev().find(|id| id.starts_with(to));
        named.unwrap().clone()
    }

    fn reply<const N: usize>(
        &mut self,
        to: &'static str,
        ok: bool,
        with: [(&'static str, Data); N],
    ) -> Vec<Data> {
        let to = self.sent_as(to);
        self.reply_to(&to, ok, with)
    }

    fn reply_to<const N: usize>(
        &mut self,
        to: &str,
        ok: bool,
        with: [(&'static str, Data); N],
    ) -> Vec<Data> {
        let Data::Map(mut msg) = map(with) else {
            panic!("no map");
        };
        msg.insert("reply".to_owned(), to.into());
        msg.insert("ok".to_owned(), ok.into());
        self.ws.send(MENDER, MENDER, Data::Map(msg));
        self.settle()
    }

    fn quiet(&mut self, status: &'static str, answers: &[&'static str]) -> Vec<Data> {
        let rows = answers
            .iter()
            .map(|text| map([("type", "answer".into()), ("text", (*text).into())]))
            .collect();
        self.quiet = Some((status, rows));
        self.publish();
        self.settle()
    }

    /// Up to where the hidden agent is asked.
    fn asked(&mut self) {
        let sent = self.breaks();
        assert_eq!(sent.len(), 1, "{sent:?}");
        // Not said before the provider took it up: it may have been undone.
        assert!(!self.says().contains(FIXING));
        let started = self.reply("mend-look", true, [
            ("case", "c1".into()),
            ("ask", "The error".into()),
        ]);
        assert_eq!(started.len(), 1, "{started:?}");
        // At once, not when an agent has started.
        assert!(self.says().contains(FIXING));
        // Where it can only answer, and away from any window.
        assert_eq!(started[0].get("mode"), Some(&"plan".into()));
        assert_eq!(started[0].get("cwd"), Some(&"user:mends".into()));
        let asked = self.reply("mend-start", true, [("chat", "q".into())]);
        assert_eq!(asked[0].get("prompt"), Some(&"The error".into()));
        assert!(self.reply("mend-prompt", true, []).is_empty());
        assert!(self.quiet("working", &[]).is_empty());
    }

    fn says(&self) -> String {
        [SHELL, MENDER]
            .map(|key| format!("{:?}", self.ws.slot(key).unwrap().view()))
            .concat()
    }
}

#[test]
fn a_window_that_breaks_is_repaired_with_no_click() {
    let mut app = App::new();
    let sent = app.breaks();
    assert_eq!(sent.len(), 1, "{sent:?}");
    let look = &sent[0];
    assert_eq!(look.get("mend_look"), Some(&"a".into()));
    assert_eq!(look.get("key"), Some(&WINDOW.into()));
    let kept = look.get("state").and_then(|state| state.get("#shown"));
    assert_eq!(
        kept.and_then(|kept| kept.get("ticked")),
        Some(&"three".into())
    );

    let mut app = App::new();
    app.asked();
    let tried = app.quiet("idle", &["EDIT"]);
    // The provider reads the answer itself, then the chat ends.
    assert_eq!(tried.len(), 2, "{tried:?}");
    assert_eq!(tried[0].get("mend_try"), Some(&"c1".into()));
    assert_eq!(tried[0].get("by"), Some(&"q".into()));
    let kept = tried[0].get("state").and_then(|state| state.get("#shown"));
    assert!(kept.is_some(), "{tried:?}");
    assert_eq!(tried[1].get("close"), Some(&"q".into()));
    assert!(app.says().contains(TESTING));
    // It still fails: another is asked, with what it says of that.
    let more = app.reply("mend-try", false, [
        ("error", "still fails".into()),
        ("ask", "Once more".into()),
    ]);
    assert_eq!(more[0].get("cwd"), Some(&"user:mends".into()), "{more:?}");
    assert!(app.says().contains(FIXING));
    app.quiet = None;
    app.publish();
    let asked = app.reply("mend-start", true, [("chat", "q".into())]);
    assert_eq!(asked[0].get("prompt"), Some(&"Once more".into()));
    assert_eq!(app.quiet("idle", &["EDIT"]).len(), 2);

    app.current = "v2";
    let ended = app.reply("mend-try", true, [
        ("chat", "a".into()),
        ("title", "Repaired by Simple".into()),
        ("version", "v2".into()),
        ("replaced", "v1".into()),
    ]);
    assert!(ended.is_empty(), "{ended:?}");
    app.publish();
    let says = app.says();
    assert!(says.contains("Fixed a problem in this window"));
    assert!(!says.contains(FIXING) && !says.contains(TESTING) && !says.contains(FAILED));
    // Until the window is another.
    app.current = "v3";
    app.publish();
    assert!(!app.says().contains("Fixed a problem"));
}

#[test]
fn it_waits_for_the_windows_own_agent_and_asks_once() {
    let mut app = App::new();
    app.status = "working";
    app.publish();
    app.settle();
    assert!(app.breaks().is_empty());
    // Done, though it may be asked to go on.
    (app.status, app.busy) = ("idle", true);
    app.publish();
    assert!(app.settle().is_empty());
    app.busy = false;
    app.publish();
    let sent = app.settle();
    assert_eq!(sent.len(), 1, "{sent:?}");
    // Refused, it is not asked again for the same.
    assert!(
        app.reply("mend-look", false, [("error", "tried".into())])
            .is_empty()
    );
    app.publish();
    assert!(app.settle().is_empty());
}

#[test]
fn one_refused_for_the_day_is_asked_again_once_there_is_room() {
    let mut app = App::new();
    app.publish();
    app.settle();
    assert_eq!(app.breaks().len(), 1);
    app.full = true;
    app.publish();
    app.settle();
    let sent = app.reply("mend-look", false, [
        ("error", "enough".into()),
        ("later", true.into()),
    ]);
    assert!(sent.is_empty(), "{sent:?}");
    app.publish();
    assert!(app.settle().is_empty());
    app.full = false;
    app.publish();
    let sent = app.settle();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].get("mend_look").is_some());
}

#[test]
fn an_agent_that_can_not_answer_ends_it() {
    let mut app = App::new();
    app.asked();
    let ended = app.quiet("failed", &[]);
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].get("close"), Some(&"q".into()));
    assert!(app.says().contains(FAILED));
    // Until the window draws again, however it came to.
    app.ws.send(WINDOW, WINDOW, map([("tick", 4.into())]));
    app.settle();
    assert!(!app.says().contains(FAILED));
}

#[test]
fn a_hidden_chat_that_vanished_ends_it_and_the_next_is_seen_to() {
    let mut app = App::new();
    app.asked();
    app.quiet = None;
    app.publish();
    app.settle();
    assert!(app.says().contains(FAILED));
    // Another error of the same window.
    app.ws.send(WINDOW, WINDOW, map([("tick", 4.into())]));
    app.settle();
    app.ws.send(WINDOW, WINDOW, map([("tick", true.into())]));
    let sent = app.settle();
    assert!(
        sent.iter().any(|msg| msg.get("mend_look").is_some()),
        "{sent:?}"
    );
}

#[test]
fn stop_ends_it_and_what_comes_after_is_not_heard() {
    let mut app = App::new();
    app.asked();
    app.ws
        .send(MENDER, MENDER, map([("mend_stop", true.into())]));
    let ended = app.settle();
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].get("close"), Some(&"q".into()));
    assert!(app.quiet("idle", &["EDIT"]).is_empty());
    let says = app.says();
    assert!(!says.contains(FIXING) && !says.contains(FAILED));
}

#[test]
fn a_late_reply_to_a_stopped_repair_leaves_the_next_one() {
    let mut app = App::new();
    app.breaks();
    app.reply("mend-look", true, [
        ("case", "c1".into()),
        ("ask", "The error".into()),
    ]);
    app.reply("mend-start", true, [("chat", "q".into())]);
    // Stopped while its prompt has no answer yet.
    let late = app.sent_as("mend-prompt");
    app.ws
        .send(MENDER, MENDER, map([("mend_stop", true.into())]));
    app.settle();
    // Another error is taken up.
    app.ws.send(WINDOW, WINDOW, map([("tick", 4.into())]));
    app.settle();
    app.ws.send(WINDOW, WINDOW, map([("tick", true.into())]));
    app.settle();
    app.reply("mend-look", true, [
        ("case", "c2".into()),
        ("ask", "Another".into()),
    ]);
    assert!(app.says().contains(FIXING));
    assert!(app.reply_to(&late, false, []).is_empty());
    assert!(app.says().contains(FIXING));
    let asked = app.reply("mend-start", true, [("chat", "r".into())]);
    assert_eq!(asked[0].get("prompt"), Some(&"Another".into()));
}

#[test]
fn stopped_before_its_chat_is_there_that_is_closed_once_it_is() {
    let mut app = App::new();
    assert_eq!(app.breaks().len(), 1);
    app.reply("mend-look", true, [
        ("case", "c1".into()),
        ("ask", "The error".into()),
    ]);
    app.ws
        .send(MENDER, MENDER, map([("mend_stop", true.into())]));
    assert!(app.settle().is_empty());
    assert!(!app.says().contains(FIXING));
    let ended = app.reply("mend-start", true, [("chat", "q".into())]);
    assert_eq!(ended.len(), 1, "{ended:?}");
    assert_eq!(ended[0].get("close"), Some(&"q".into()));
    assert!(!app.says().contains(FAILED));
}

#[test]
fn a_repair_being_tried_is_not_stopped_so_what_it_wrote_is_said() {
    let mut app = App::new();
    app.asked();
    assert_eq!(app.quiet("idle", &["EDIT"]).len(), 2);
    app.ws
        .send(MENDER, MENDER, map([("mend_stop", true.into())]));
    assert!(app.settle().is_empty());
    app.current = "v2";
    app.reply("mend-try", true, [
        ("chat", "a".into()),
        ("title", "Repaired by Simple".into()),
        ("version", "v2".into()),
        ("replaced", "v1".into()),
    ]);
    app.publish();
    assert!(app.says().contains("Fixed a problem in this window"));
}

#[test]
fn a_repair_of_a_window_not_shown_is_not_said_of_the_one_that_is() {
    let mut app = App::new();
    app.asked();
    assert_eq!(app.quiet("idle", &["EDIT"]).len(), 2);
    app.reply("mend-try", true, [
        ("chat", "another".into()),
        ("title", "Repaired by Simple".into()),
        ("version", "v1".into()),
        ("replaced", "v0".into()),
    ]);
    let says = app.says();
    assert!(!says.contains("Fixed a problem") && !says.contains(FAILED));
}

#[test]
fn turned_off_a_broken_window_stays_as_it_is() {
    let mut app = App::new();
    app.on = false;
    app.publish();
    assert!(app.breaks().is_empty());
}

fn change_editor(ws: &Workspace) -> Option<String> {
    (0..=1)
        .map(|room| format!("shell/window-frame#w1-{room}/change-this#edit-a"))
        .find(|name| ws.slot(name).is_some())
}

#[test]
fn change_this_flag_removes_the_picker_without_resetting_the_window() {
    let mut app = App::new();
    let ws = &mut app.ws;
    ws.set_host("config", map([("show_unread_count", true.into())]));
    let editor = change_editor(ws).expect("the picker is enabled by default");
    ws.send(WINDOW, WINDOW, map([("tick", Data::Integer(4))]));
    ws.send(&editor, &editor, "menu".into());
    ws.set_host("config", map([("change_this", false.into())]));
    assert!(change_editor(ws).is_none());
    assert_eq!(
        ws.slot(WINDOW).unwrap().state_field("ticked"),
        Some(Data::Integer(4))
    );
    ws.send(WINDOW, WINDOW, map([("tick", Data::Integer(7))]));
    ws.set_host("config", map([("change_this", true.into())]));
    assert_eq!(change_editor(ws), Some(editor));
    assert_eq!(
        ws.slot(WINDOW).unwrap().state_field("ticked"),
        Some(Data::Integer(7))
    );
}

#[test]
fn change_this_picks_only_in_its_window_and_does_not_attach_the_report() {
    let mut app = App::new();
    let editor =
        change_editor(&app.ws).expect("the shell mounts a picker for its local chat window");
    let pick = |ws: &mut Workspace, owner: &'static str| {
        ws.app_topic(
            "inspect",
            &editor,
            map([
                ("picked", true.into()),
                ("mod", owner.into()),
                ("element", "Tick".into()),
                ("at", "/local/main.luau:6".into()),
                ("report", "private state".into()),
            ]),
        );
    };
    let field = |ws: &Workspace, name| ws.slot(&editor).unwrap().state_field(name);
    pick(&mut app.ws, "window-1#shown-elsewhere");
    assert_eq!(field(&app.ws, "target"), Some(Data::Nil));
    app.ws.send(&editor, &editor, "menu".into());
    assert_eq!(field(&app.ws, "menu"), Some(true.into()));
    pick(&mut app.ws, "window-1#shown/counter#one");
    assert_eq!(field(&app.ws, "target"), Some("Tick · main.luau:6".into()));
    assert_eq!(field(&app.ws, "menu"), Some(Data::Nil));
    assert_eq!(field(&app.ws, "phase"), Some("edit".into()));
    let slot = app.ws.slot(&editor).unwrap();
    assert!(slot.error().is_none(), "{:?}", slot.error());
    assert!(!format!("{:?}", slot.state()).contains("private state"));
    assert!(app.settle().is_empty());
    app.ws.send(&editor, &editor, "cancel".into());
    assert_eq!(field(&app.ws, "target"), Some(Data::Nil));
    assert!(app.ws.slot(WINDOW).is_some());
}

fn begin_change(app: &mut App) -> String {
    let editor = change_editor(&app.ws).unwrap();
    let ws = &mut app.ws;
    ws.app_topic(
        "inspect",
        &editor,
        map([
            ("picked", true.into()),
            ("mod", WINDOW.into()),
            ("element", "untrusted label".into()),
            ("at", "/private/main.luau:8".into()),
        ]),
    );
    ws.send(
        &editor,
        &editor,
        map([("msg", "draft".into()), ("value", "Bigger".into())]),
    );
    let plan = map([("agent", "claude".into()), ("mode", "plan".into())]);
    ws.send(&editor, &editor, map([("begin", plan)]));
    assert_eq!(
        ws.slot(&editor).unwrap().state_field("phase"),
        Some("start".into())
    );
    editor
}

fn prompted(app: &mut App) -> String {
    let editor = begin_change(app);
    let ws = &mut app.ws;
    ws.send(
        &editor,
        &editor,
        map([
            ("reply", "change-start-1".into()),
            ("ok", true.into()),
            ("chat", "q".into()),
        ]),
    );
    for (from, request) in ws.take_requests() {
        if let Request::WindowState(asked) = request {
            let answer = ws.answer_window_state(&asked, Default::default());
            ws.send(&from, &from, answer);
        }
    }
    let messages = ws.take_outbox();
    let ask = messages
        .iter()
        .find(|(_, _, m)| m.get("phase") == Some(&"prepare".into()))
        .unwrap();
    assert_eq!(ask.2.get("target"), Some(&"main.luau:8".into()));
    assert_eq!(ask.2.get("base"), Some(&"v1".into()));
    assert!(!format!("{ask:?}").contains("untrusted label"));
    ws.send(
        &editor,
        &editor,
        map([
            ("reply", "change-prepare-1".into()),
            ("ok", true.into()),
            ("ask", "test".into()),
            ("base", "v1".into()),
        ]),
    );
    ws.send(
        &editor,
        &editor,
        map([("reply", "change-prompt-1".into()), ("ok", true.into())]),
    );
    editor
}

fn waiting(app: &mut App) -> String {
    let editor = prompted(app);
    app.quiet("working", &[]);
    editor
}

#[test]
fn change_this_waits_for_the_turn_when_the_prompt_arrives_before_work_starts() {
    let mut app = App::new();
    let editor = prompted(&mut app);
    let user = map([("type", "user".into())]);
    app.quiet = Some(("idle", vec![user.clone()]));
    app.publish();
    assert_eq!(
        app.ws.slot(&editor).unwrap().state_field("phase"),
        Some("waiting".into())
    );
    app.quiet = Some(("idle", vec![user, map([("type", "turn".into())])]));
    app.publish();
    let slot = app.ws.slot(&editor).unwrap();
    assert_eq!(slot.state_field("phase"), Some(Data::Nil));
    assert!(matches!(slot.state_field("error"), Some(Data::String(_))));
}

#[test]
fn change_this_disabling_before_start_reply_releases_the_request() {
    let mut app = App::new();
    begin_change(&mut app);
    app.ws
        .set_host("config", map([("change_this", false.into())]));
    assert!(
        app.ws
            .take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("release_change") == Some(&true.into()))
    );
}

#[test]
fn change_this_detects_disappearance_and_empty_completion() {
    let mut app = App::new();
    for ending in [None, Some(("idle", Vec::new()))] {
        let mut run = App::new();
        let editor = waiting(&mut run);
        run.quiet = ending;
        run.publish();
        let slot = run.ws.slot(&editor).unwrap();
        assert_eq!(slot.state_field("phase"), Some(Data::Nil));
        assert!(matches!(slot.state_field("error"), Some(Data::String(_))));
        assert!(
            run.ws
                .take_outbox()
                .iter()
                .any(|(_, _, msg)| msg.get("release_change").is_some())
        );
    }
    app.current = "v2";
    let editor = change_editor(&app.ws).unwrap();
    app.ws.app_topic(
        "inspect",
        &editor,
        map([("picked", true.into()), ("mod", WINDOW.into())]),
    );
    app.publish();
    app.ws.send(
        &editor,
        &editor,
        map([("msg", "draft".into()), ("value", "Make bold".into())]),
    );
    app.ws.send(&editor, &editor, map([("begin", true.into())]));
    assert_eq!(
        app.ws.slot(&editor).unwrap().state_field("phase"),
        Some(Data::Nil)
    );
    assert!(
        !app.ws
            .take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("start").is_some())
    );
}

#[test]
fn change_this_comparison_keeps_the_live_instance_and_requires_review() {
    let mut app = App::with_window(&LIST.replace("return mod {", "return mod { saved = false,"));
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "window/main.luau", LIST);
    let entries = crate::entries::Entries::default();
    let preview = entries
        .add_tryout(
            "demo",
            dir.path().join("window"),
            &serde_json::json!({"#shown":{"ticked":3}}),
        )
        .unwrap();
    app.ws.set_roots(entries.apply(app.ws.roots().clone()));
    let editor = waiting(&mut app);
    app.ws.send(WINDOW, WINDOW, map([("tick", 17.into())]));
    app.quiet("idle", &["EDIT"]);
    let ws = &mut app.ws;
    let field = |ws: &Workspace| ws.slot(&editor).unwrap().state_field("phase");
    assert_eq!(field(ws), Some("stage".into()));
    ws.send(
        &editor,
        &editor,
        map([
            ("reply", "change-stage-1".into()),
            ("ok", true.into()),
            ("token", "demo".into()),
            ("preview", preview.into()),
            ("review", "- old\n+ new".into()),
        ]),
    );
    assert_eq!(field(ws), Some("compare".into()));
    assert_eq!(ws.slot(&editor).unwrap().error(), None);
    assert_eq!(
        ws.slot("tryout:demo#shown").unwrap().state_field("ticked"),
        Some(3.into())
    );
    ws.send(&editor, &editor, "apply".into());
    assert_eq!(field(ws), Some("compare".into()));
    for msg in ["toggle", "toggle", "review", "back", "cancel"] {
        ws.send(&editor, &editor, msg.into());
        assert_eq!(ws.slot(&editor).unwrap().error(), None);
        assert_eq!(
            ws.slot(WINDOW).unwrap().state_field("ticked"),
            Some(17.into()),
            "{msg}"
        );
        if msg == "review" {
            assert_eq!(field(ws), Some("review".into()));
        }
    }
    assert!(ws.slot("tryout:demo#shown").is_none());
    assert!(
        ws.take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("phase") == Some(&"discard".into()))
    );
}

#[test]
fn change_this_large_tryout_state_is_confined_and_never_saved() {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"return mod {view=function() return ui.mount { "tryout:copy", id="shown" } end}"#,
    );
    write(
        dir.path(),
        "copy/main.luau",
        r#"return mod {
        init=function(previous) return previous or {note="empty"} end,
        update=function(state) state.note="secret"; return state, {{to="provider:chat",msg="leaked"}} end,
        view=function(state) return ui.text("ok") end,
    }"#,
    );
    let entries = crate::entries::Entries::default();
    // Valid individual strings, with a combined snapshot over the received-file cap.
    let note = "é".repeat(265_000);
    entries
        .add_tryout(
            "copy",
            dir.path().join("copy"),
            &serde_json::json!({"#shown":{"note": note, "other": note}}),
        )
        .unwrap();
    let memory = Memory::default();
    let mut ws = Workspace::open_with(
        entries.apply(Roots::new([dir.path().to_owned()])),
        false,
        Some(Box::new(memory.clone())),
    );
    let key = "tryout:copy#shown";
    let state = ws.slot(key).unwrap().state_field("note");
    assert!(state == Some(note.clone().into()));
    assert!(ws.slot(key).unwrap().state_field("other") == Some(note.into()));
    ws.send(key, key, "edit".into());
    assert_eq!(
        ws.slot(key).unwrap().state_field("note"),
        Some("secret".into())
    );
    assert!(ws.take_outbox().is_empty());
    ws.flush();
    assert!(!memory.0.borrow().0.keys().any(|k| k.contains("tryout:")));
}

#[test]
#[ignore = "timing: cargo test -p moonframe-core change_this_cost -- --ignored --nocapture"]
fn change_this_cost() {
    let mut app = App::new();
    let mut samples = [Vec::new(), Vec::new()];
    for round in 0..8 {
        for enabled in [round % 2 == 0, round % 2 != 0] {
            app.ws
                .set_host("config", map([("change_this", enabled.into())]));
            assert_eq!(change_editor(&app.ws).is_some(), enabled);
            let start = std::time::Instant::now();
            for tick in 1..=50 {
                app.ws
                    .send(WINDOW, WINDOW, map([("tick", Data::Integer(tick))]));
            }
            samples[usize::from(enabled)].push(start.elapsed() / 50);
        }
    }
    for (mode, mut times) in ["disabled", "enabled"].into_iter().zip(samples) {
        times.sort_unstable();
        eprintln!(
            "Change this {mode}, median per window update {:?}",
            times[times.len() / 2]
        );
    }
}
