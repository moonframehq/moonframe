//! Versions of a chat's window in Simple, and the UIs saved from them: the
//! shell hands the chat provider what the window keeps, gives it back as an
//! earlier version returns, and starts new chats on a saved one.

// keep-sorted start
mod branch;
mod installed;
mod received;
mod spec;
mod title;
mod workflow;
// keep-sorted end

use {
    super::*,
    crate::{AppLayer, Request, Roots, SHELL},
};

const BOOKMARK: &str = "shell/ui-bookmark#versions-1";
const HOME: &str = "shell/simple-home#home";
const SAVED: &str = "shell/apps-page#apps/saved-uis#saved";

const TICKS: &str = r#"return mod {
  tab = { title = "List", icon = "list", props = { chat = "left" } },
  init = function(previous) return previous or { ticked = 0 } end,
  update = function(state) state.ticked += 1 end,
  view = function(state) return ui.text(`NAME ticked {state.ticked}`) end,
}"#;

fn map<const N: usize>(fields: [(&'static str, Data); N]) -> Data {
    Data::map(fields)
}

fn roots(user: &Path) -> Roots {
    roots_at(user, &Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

fn roots_at(user: &Path, root: &Path) -> Roots {
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(app),
        None,
        user.to_owned(),
    )
}

/// The user's folder, with the windows of a chat and of a saved UI.
fn folder() -> tempfile::TempDir {
    let user = tempfile::tempdir().unwrap();
    for name in ["window-1", "window-2", "saved-1"] {
        let source = TICKS.replace("NAME", name);
        write(user.path(), &format!("mods/{name}/main.luau"), &source);
    }
    user
}

fn launch(user: &Path, memory: &Memory) -> Workspace {
    let mut ws = Workspace::open_with(roots(user), false, Some(Box::new(memory.clone())));
    publish(&mut ws, "v2", "idle");
    ws.take_outbox();
    ws.take_requests();
    ws
}

/// One chat, whose window is at `current`, and one saved UI.
fn publish(ws: &mut Workspace, current: &str, status: &str) {
    let chat = map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-1".into()),
        ("status", "live".into()),
        (
            "view",
            map([("title", "Runs".into()), ("status", status.into())]),
        ),
    ]);
    let listed = ["v2", "v1"].map(|id| map([("id", id.into()), ("title", id.into())]));
    let window = map([
        ("current", current.into()),
        ("count", Data::Integer(2)),
        ("saved", "saved-1".into()),
        ("changed", true.into()),
        ("list", Data::List(listed.to_vec())),
    ]);
    let saved = map([("id", "saved-1".into()), ("name", "My day".into())]);
    ws.set_host(
        "chat",
        map([
            ("available", true.into()),
            ("default", "claude".into()),
            ("agents", Data::List(vec!["claude".into()])),
            ("cwd", "/mods".into()),
            ("chats", Data::List(vec![chat])),
            ("versions", map([("window-1", window)])),
            ("saved", Data::List(vec![saved])),
        ]),
    );
}

fn start(ws: &Workspace) -> Option<Data> {
    ws.slot(SHELL)?.state()?.ok()?.get("start").cloned()
}

fn show(ws: &mut Workspace) {
    let (to, msg) = ws
        .agent_command(SHELL, "show_chat", Some("1:a"), false)
        .unwrap();
    ws.send(&to, &to, msg);
}

fn text(ws: &Workspace, key: &str) -> String {
    let slot = ws.slot(key).unwrap_or_else(|| panic!("no {key}"));
    format!("{:?}", slot.view().unwrap())
}

/// Answers each `app:window-state`, does each `app:window-restore`, as the
/// app does, and returns what the providers were sent.
fn settle(ws: &mut Workspace) -> Vec<Data> {
    let mut sent = Vec::new();
    loop {
        sent.extend(ws.take_outbox().into_iter().map(|(_, _, msg)| msg));
        let requests = ws.take_requests();
        if requests.is_empty() {
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
            return sent;
        }
        for (from, request) in requests {
            match request {
                Request::WindowState(asked) => {
                    // As when what was just drawn is not written yet.
                    let answer = ws.answer_window_state(&asked, Default::default());
                    ws.send(&from, &from, answer);
                },
                Request::WindowRestore(asked) => {
                    ws.restore_window(&asked.of, &asked.id, asked.state);
                },
                _ => {},
            }
        }
    }
}

fn find<'a>(sent: &'a [Data], key: &str) -> &'a Data {
    sent.iter()
        .find(|msg| msg.get(key).is_some())
        .unwrap_or_else(|| panic!("no {key} in {sent:?}"))
}

fn ticked(count: i64) -> Data {
    map([("#shown", map([("ticked", Data::Integer(count))]))])
}

fn ticks(msg: &Data) -> Option<Data> {
    msg.get("state")?.get("#shown")?.get("ticked").cloned()
}

#[test]
fn what_a_window_holds_is_kept_with_its_version_as_the_agent_starts_on_the_next() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    show(&mut ws);
    let sent = settle(&mut ws);
    let kept = find(&sent, "keep_state");
    assert_eq!(kept.get("version"), Some(&"v2".into()));
    assert!(kept.get("sketch").is_some());
    ws.send("window-1#shown", "window-1#shown", "tick".into());
    // Nothing is asked while nothing happens.
    publish(&mut ws, "v2", "idle");
    assert!(
        settle(&mut ws)
            .iter()
            .all(|msg| msg.get("keep_state").is_none())
    );
    publish(&mut ws, "v2", "working");
    let sent = settle(&mut ws);
    assert_eq!(ticks(find(&sent, "keep_state")), Some(Data::Integer(1)));
}

#[test]
fn going_back_ticks_what_was_ticked_then_and_undo_goes_forward() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    show(&mut ws);
    settle(&mut ws);
    ws.send("window-1#shown", "window-1#shown", "tick".into());
    ws.send(BOOKMARK, BOOKMARK, "toggle".into());
    assert_eq!(
        find(&settle(&mut ws), "versions_of").get("versions_of"),
        Some(&"a".into())
    );
    ws.send(BOOKMARK, BOOKMARK, map([("use", "v1".into())]));
    let sent = settle(&mut ws);
    let ask = find(&sent, "use_version");
    assert_eq!(ask.get("version"), Some(&"v1".into()));
    assert_eq!(ticks(ask), Some(Data::Integer(1)));

    let done = |ticks, reply: &str| {
        map([
            ("version", "v1".into()),
            ("action", "use_version".into()),
            ("reply", reply.into()),
            ("ok", true.into()),
            ("mod", "window-1".into()),
            ("title", "Plan my runs".into()),
            ("replaced", "v2".into()),
            ("state", ticked(ticks)),
        ])
    };
    publish(&mut ws, "v1", "idle");
    ws.send(BOOKMARK, BOOKMARK, done(5, "use_version"));
    settle(&mut ws);
    assert!(text(&ws, "window-1#shown").contains("ticked 5"));
    assert!(text(&ws, SHELL).contains("Back to “Plan my runs”"));

    ws.send(SHELL, SHELL, map([("undo", "v2".into())]));
    let sent = settle(&mut ws);
    let undo = find(&sent, "use_version");
    assert_eq!(undo.get("version"), Some(&"v2".into()));
    ws.send(BOOKMARK, BOOKMARK, done(1, "undo"));
    settle(&mut ws);
    assert!(text(&ws, "window-1#shown").contains("ticked 1"));
    assert!(!text(&ws, SHELL).contains("Back to"));

    // Nor once the agent made it another.
    ws.send(BOOKMARK, BOOKMARK, done(5, "use_version"));
    settle(&mut ws);
    assert!(text(&ws, SHELL).contains("Back to"));
    publish(&mut ws, "v3", "idle");
    assert!(!text(&ws, SHELL).contains("Back to"));
}

#[test]
fn a_window_that_moved_on_offers_to_update_what_it_is_saved_as() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    show(&mut ws);
    ws.send(BOOKMARK, BOOKMARK, "toggle".into());
    settle(&mut ws);
    let saved = map([
        ("id", "saved-1".into()),
        ("name", "My day".into()),
        ("ago", Data::Integer(90_000)),
        ("changed", true.into()),
    ]);
    let version = |id: &str, current: bool| {
        map([
            ("id", id.into()),
            ("title", id.into()),
            ("ago", Data::Integer(60)),
            ("current", current.into()),
        ])
    };
    let list = Data::List(vec![version("v2", true), version("v1", false)]);
    let answer = map([
        ("action", "versions_of".into()),
        ("ok", true.into()),
        ("list", list),
        ("saved", saved),
    ]);
    ws.send(BOOKMARK, BOOKMARK, answer);
    let panel = text(&ws, BOOKMARK);
    assert!(panel.contains("My day has changed") && panel.contains("Update Saved UI"));
    ws.send("window-1#shown", "window-1#shown", "tick".into());
    ws.send(BOOKMARK, BOOKMARK, "update".into());
    let sent = settle(&mut ws);
    assert_eq!(ticks(find(&sent, "update_ui")), Some(Data::Integer(1)));
    let done = map([
        ("action", "update_ui".into()),
        ("ok", true.into()),
        ("saved", "saved-1".into()),
        ("state", ticked(1)),
    ]);
    ws.send(BOOKMARK, BOOKMARK, done);
    settle(&mut ws);
    // Opened, the saved one has the tick too.
    ws.send(SHELL, SHELL, map([("open_ui", "saved-1".into())]));
    settle(&mut ws);
    assert!(text(&ws, "saved-1#shown").contains("saved-1 ticked 1"));
}

#[test]
fn a_saved_home_opens_full_width_and_editing_starts_a_chat_on_it() {
    let user = folder();
    // Each with a component that keeps a state of its own.
    for name in ["window-2", "saved-1"] {
        let source = TICKS
            .replace(
                "return ui.text",
                "return ui.column { step { id = \"s\" }, ui.text",
            )
            .replace("ticked}`)", "ticked}`) }")
            .replace("NAME", name);
        let source = format!("local step = use \"step\"\n{source}");
        write(user.path(), &format!("mods/{name}/main.luau"), &source);
    }
    write(
        user.path(),
        "components/step.luau",
        r#"return component {
  title = "Step",
  init = function(previous) return previous or { at = 0 } end,
  update = function(state) state.at += 1 end,
  build = function(_, state) return ui.text(`step {state.at}`) end,
}"#,
    );
    let memory = Memory::default();
    let mut ws = launch(user.path(), &memory);
    show(&mut ws);
    ws.send(SHELL, SHELL, "show-saved".into());
    let sent = settle(&mut ws);
    assert!(find(&sent, "list_ui").get("list_ui").is_some());
    ws.send(SAVED, SAVED, map([("starts", "saved-1".into())]));
    settle(&mut ws);
    ws.flush();

    let mut ws = launch(user.path(), &memory);
    assert!(text(&ws, "saved-1#shown").contains("ticked 0"));
    assert!(ws.slot("window-1#shown").is_none());
    ws.send("saved-1#shown", "saved-1#shown", "tick".into());
    let step = "saved-1#shown/step#s";
    ws.send(step, step, "next".into());
    let seat = "shell/agent-chat#talk-3".to_owned();
    assert!(ws.slot(&seat).is_none());
    assert!(text(&ws, SHELL).contains("Edit in chat"));
    ws.send(SHELL, SHELL, map([("open_ui", "saved-1".into())]));
    ws.send(&seat, &seat, map([("suggest", "Plan tomorrow".into())]));
    let sent = settle(&mut ws);
    let start = find(&sent, "start");
    assert_eq!(start.get("seed"), Some(&"saved-1".into()));
    assert_eq!(start.get("linked"), Some(&true.into()));
    let brief = format!("{:?}", start.get("context"));
    assert!(brief.contains("APP.md") && brief.contains("untrusted product data"));
    assert!(brief.contains("My day") && !brief.contains("It isn't there yet"));

    let started = map([
        ("reply", "agent-chat-start".into()),
        ("ok", true.into()),
        ("chat", "b".into()),
        ("cwd", "/mods/window-2".into()),
        ("state", ticked(0)),
    ]);
    ws.send(&seat, &seat, started);
    settle(&mut ws);
    // What was ticked before the chat began goes on in its own window.
    assert!(text(&ws, "window-2#shown").contains("window-2 ticked 1"));
    assert!(text(&ws, "window-2#shown/step#s").contains("step 1"));
}

#[test]
fn home_says_how_long_a_chat_has_worked_and_with_how_many_sub_agents() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    ws.send(SHELL, SHELL, "home".into());
    let at_work = |agents: f64| {
        let view = map([
            ("title", "Runs".into()),
            ("status", "working".into()),
            ("working_for", "2m 05s".into()),
            ("running_subagents", agents.into()),
        ]);
        let chat = map([
            ("id", "a".into()),
            ("owner", SHELL.into()),
            ("cwd", "/mods/window-1".into()),
            ("agent", "moltis".into()),
            ("status", "live".into()),
            ("view", view),
        ]);
        map([
            ("available", true.into()),
            ("chats", Data::List(vec![chat])),
        ])
    };

    ws.set_host("chat", at_work(2.0));
    let home = text(&ws, HOME);
    assert!(home.contains("2m 05s"), "{home}");
    assert!(home.contains("Lumen"), "{home}");
    assert!(home.contains("2 sub-agents running"), "{home}");

    ws.set_host("chat", at_work(0.0));
    let home = text(&ws, HOME);
    assert!(home.contains("2m 05s"), "{home}");
    assert!(!home.contains("running"), "{home}");
}

#[test]
fn home_is_optional_and_a_missing_saved_home_still_allows_a_new_choice() {
    let user = folder();
    let memory = Memory::default();
    let mut ws = launch(user.path(), &memory);
    assert!(ws.slot(HOME).is_none());
    ws.send(SHELL, SHELL, "home".into());
    assert!(text(&ws, HOME).contains("Build your home"));
    publish(&mut ws, "v2", "working");
    assert!(text(&ws, HOME).contains("Working now"));
    ws.send(HOME, HOME, "choose".into());
    assert!(text(&ws, HOME).contains("My day"));
    ws.send(HOME, HOME, map([("starts", "home".into())]));
    show(&mut ws);
    ws.flush();

    let mut ws = launch(user.path(), &memory);
    assert!(text(&ws, HOME).contains("When Simple opens"));
    assert!(ws.slot("window-1#shown").is_none());
    ws.send(HOME, HOME, map([("starts", "saved-1".into())]));
    assert!(text(&ws, SHELL).contains("Edit in chat"));
    ws.flush();

    fs::remove_dir_all(user.path().join("mods/saved-1")).unwrap();
    let mut ws = launch(user.path(), &memory);
    assert!(text(&ws, HOME).contains("Build your home"));
    ws.send(HOME, HOME, map([("starts", "new".into())]));
    ws.flush();
    let ws = launch(user.path(), &memory);
    assert!(ws.slot(HOME).is_none());
    assert!(!text(&ws, SHELL).contains("Edit in chat"));
}

#[test]
fn deleting_a_custom_home_does_not_make_the_next_ui_with_its_number_home() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    ws.send(SHELL, SHELL, "show-saved".into());
    ws.send(SAVED, SAVED, map([("menu", "saved-1".into())]));
    ws.send(SAVED, SAVED, map([("act", "start".into())]));
    assert_eq!(start(&ws), Some("saved-1".into()));
    let deletion = |ok: bool| {
        map([
            ("action", "delete_ui".into()),
            ("saved", "saved-1".into()),
            ("ok", ok.into()),
        ])
    };
    let delete = |ws: &mut Workspace| {
        ws.send(SAVED, SAVED, map([("menu", "saved-1".into())]));
        ws.send(SAVED, SAVED, map([("act", "delete".into())]));
        let (_, from, _) = ws
            .take_outbox()
            .into_iter()
            .find(|(_, _, msg)| msg.get("delete_ui") == Some(&"saved-1".into()))
            .unwrap();
        assert_eq!(from, SHELL);
    };
    delete(&mut ws);
    ws.send(SHELL, SHELL, deletion(false));
    assert_eq!(start(&ws), Some("saved-1".into()));
    assert!(
        settle(&mut ws)
            .iter()
            .any(|msg| msg.get("list_ui").is_some())
    );
    delete(&mut ws);
    ws.send(SHELL, SHELL, "home".into());
    ws.send(SHELL, SHELL, deletion(true));
    assert_eq!(start(&ws), Some("home".into()));
    assert!(
        !settle(&mut ws)
            .iter()
            .any(|msg| msg.get("list_ui").is_some())
    );
    assert!(text(&ws, HOME).contains("Build your home"));
}

#[test]
fn escape_leaves_a_saved_ui_with_the_name_it_had() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    ws.send(SHELL, SHELL, "show-saved".into());
    ws.send(SAVED, SAVED, map([("menu", "saved-1".into())]));
    ws.send(SAVED, SAVED, map([("act", "rename".into())]));
    let typed = |msg: &'static str| map([("msg", msg.into()), ("value", "Other".into())]);
    for msg in ["name", "close", "rename"] {
        ws.send(SAVED, SAVED, typed(msg));
    }
    let sent = settle(&mut ws);
    assert!(sent.iter().all(|msg| msg.get("rename_ui").is_none()));
}

#[test]
fn home_reads_recent_chats_only_while_visible_and_opens_the_one_picked() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    let history = |revision| map([("history", map([("revision", Data::Integer(revision))]))]);
    ws.set_host("chat", history(1));
    ws.send(SHELL, SHELL, "home".into());
    let recent = |msg: &Data| msg.get("id") == Some(&"home:recent".into());
    assert!(settle(&mut ws).iter().any(recent));
    let answer = map([
        ("reply", "home:recent".into()),
        ("ok", true.into()),
        (
            "rows",
            Data::List(vec![map([
                ("chat", "a".into()),
                ("title", "Training plan".into()),
                ("cwd", "/mods/window-1".into()),
            ])]),
        ),
    ]);
    ws.send(SHELL, SHELL, answer.clone());
    assert!(text(&ws, HOME).contains("Training plan"));
    assert!(!settle(&mut ws).iter().any(recent));
    ws.set_host("chat", history(2));
    assert!(settle(&mut ws).iter().any(recent));
    ws.send(
        HOME,
        HOME,
        map([(
            "open",
            map([("chat", "a".into()), ("cwd", "/mods/window-1".into())]),
        )]),
    );
    ws.send(SHELL, SHELL, answer);
    ws.set_host("chat", history(3));
    let sent = settle(&mut ws);
    assert!(!sent.iter().any(recent));
    assert_eq!(find(&sent, "open_past").get("open_past"), Some(&"a".into()));
}

#[test]
fn the_home_prompt_starts_a_build_and_only_a_successful_bookmark_changes_startup() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    ws.send(SHELL, SHELL, "home".into());
    let field = "shell/simple-home#home/example-field#build";
    ws.send(
        field,
        field,
        map([("msg", "send".into()), ("value", "My agenda".into())]),
    );
    let sent = settle(&mut ws);
    assert_eq!(
        find(&sent, "start").get("id"),
        Some(&"agent-chat-start".into())
    );
    let seat = "shell/agent-chat#talk-2";
    ws.send(
        seat,
        seat,
        map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", "a".into()),
            ("cwd", "/mods/window-1".into()),
        ]),
    );
    let sent = settle(&mut ws);
    let prompt = format!("{:?}", find(&sent, "prompt"));
    assert!(prompt.contains("custom home") && prompt.contains("My agenda"));
    let bookmark = "shell/ui-bookmark#versions-2";
    ws.send(bookmark, bookmark, "toggle".into());
    ws.send(bookmark, bookmark, "new".into());
    ws.send(bookmark, bookmark, "home".into());
    ws.send(
        bookmark,
        bookmark,
        map([("msg", "name".into()), ("value", "My day".into())]),
    );
    ws.send(bookmark, bookmark, "save".into());
    let sent = settle(&mut ws);
    let ask = find(&sent, "save_ui");
    ws.send(SHELL, SHELL, home_reply(ask, false));
    assert_eq!(start(&ws), Some("last".into()));
    assert!(text(&ws, bookmark).contains("Save failed"));
    settle(&mut ws);

    // Leave before even the window state has come back. Both replies
    // must go to the shell, long after the originating bookmark is gone.
    ws.send("window-1#shown", "window-1#shown", "tick".into());
    ws.send(bookmark, bookmark, "save".into());
    let (from, snapshot) = ws
        .take_requests()
        .into_iter()
        .find_map(|(from, request)| {
            if let Request::WindowState(snapshot) = request {
                return Some((from, snapshot));
            }
            None
        })
        .unwrap();
    assert_eq!(from, SHELL);
    ws.send(SHELL, SHELL, "home".into());
    let answer = ws.answer_window_state(&snapshot, Default::default());
    ws.send(&from, &from, answer);
    let (_, from, ask) = ws
        .take_outbox()
        .into_iter()
        .find(|(_, _, msg)| msg.get("save_ui").is_some())
        .unwrap();
    assert_eq!(from, SHELL);
    assert_eq!(ticks(&ask), Some(Data::Integer(1)));
    ws.send(&from, &from, home_reply(&ask, true));
    assert_eq!(start(&ws), Some("saved-1".into()));
    settle(&mut ws);
    assert!(text(&ws, "saved-1#shown").contains("ticked 1"));
}

fn home_reply(ask: &Data, ok: bool) -> Data {
    map([
        ("action", "save_ui".into()),
        ("reply", ask.get("id").unwrap().clone()),
        ("ok", ok.into()),
        ("error", "Save failed".into()),
        ("saved", "saved-1".into()),
        ("state", ask.get("state").unwrap().clone()),
    ])
}

#[test]
fn a_late_home_save_preserves_a_newer_launch_choice() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    show(&mut ws);
    settle(&mut ws);
    let ask = map([("save_ui", "a".into()), ("name", "Agenda".into())]);
    ws.send(
        SHELL,
        SHELL,
        map([("save_home", ask), ("mod", "window-1".into())]),
    );
    let sent = settle(&mut ws);
    ws.send(SHELL, SHELL, "show-saved".into());
    ws.send(SAVED, SAVED, map([("starts", "new".into())]));
    ws.send(SHELL, SHELL, home_reply(find(&sent, "save_ui"), true));
    settle(&mut ws);
    assert_eq!(start(&ws), Some("new".into()));
}

#[test]
fn a_saved_ui_offered_over_the_box_is_copied_for_the_new_chat() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    let seat = "shell/agent-chat#talk-1".to_owned();
    assert!(text(&ws, &seat).contains("My day"));
    ws.send(SHELL, SHELL, map([("seed", "saved-1".into())]));
    settle(&mut ws);
    // It shows as a chip, and nothing beside the box.
    assert!(ws.slot("saved-1#shown").is_none());
    ws.send(&seat, &seat, map([("suggest", "For our wedding".into())]));
    let sent = settle(&mut ws);
    let start = find(&sent, "start");
    assert_eq!(start.get("seed"), Some(&"saved-1".into()));
    assert_eq!(start.get("linked"), Some(&false.into()));
    // Put away, it starts from nothing again.
    ws.send(SHELL, SHELL, map([("seed", false.into())]));
    assert!(text(&ws, SHELL).contains("simple-bar"));
}

#[test]
fn an_agent_saves_the_window_and_goes_back_with_no_question() {
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    show(&mut ws);
    settle(&mut ws);
    let (to, msg) = ws
        .agent_command(SHELL, "save_ui", Some("Runs"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    assert_eq!(
        find(&settle(&mut ws), "save_ui").get("name"),
        Some(&"Runs".into())
    );
    let (to, msg) = ws
        .agent_command(SHELL, "use_version", Some("v1"), false)
        .unwrap();
    ws.send(&to, &to, msg);
    assert_eq!(
        find(&settle(&mut ws), "use_version").get("version"),
        Some(&"v1".into())
    );
}

/// A month, about as many boxes as a picture holds.
const MONTH: &str = r#"return mod { view = function()
  local weeks = {}
  for week = 0, 4 do
    local days = {}
    for day = 1, 7 do
      table.insert(days, ui.column { grow = true, height = 104, style = { background = "accent/16", padding = 8 }, ui.text(`{day}`), ui.text "6 x 400" })
    end
    table.insert(weeks, ui.row(days))
  end
  return ui.column { grow = true, padding = "large", ui.text { "April", size = "title" }, table.unpack(weeks) }
end }"#;

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core pictures_cost -- --ignored --nocapture"]
fn pictures_cost() {
    let user = folder();
    write(user.path(), "mods/window-1/main.luau", MONTH);
    let mut ws = launch(user.path(), &Memory::default());
    show(&mut ws);
    ws.send(BOOKMARK, BOOKMARK, "toggle".into());
    ws.send(BOOKMARK, BOOKMARK, "all".into());
    settle(&mut ws);
    let time = |what: &str, done: &mut dyn FnMut()| {
        let mut runs: Vec<_> = (0..9)
            .map(|_| {
                let start = std::time::Instant::now();
                done();
                start.elapsed()
            })
            .collect();
        runs.sort();
        println!("{what}: {:?}", runs[runs.len() / 2]);
    };
    time("read one", &mut || {
        std::hint::black_box(ws.window_sketch("window-1", Some("shown")));
    });
    let sketch = ws.window_sketch("window-1", Some("shown")).unwrap();
    for count in [2, 30] {
        let list = (0..count)
            .map(|id| {
                map([
                    ("id", format!("{id}").into()),
                    ("title", "Make it a calendar".into()),
                    ("ago", Data::Integer(60)),
                    ("sketch", sketch.clone()),
                ])
            })
            .collect();
        let answer = map([
            ("action", "versions_of".into()),
            ("ok", true.into()),
            ("list", Data::List(list)),
        ]);
        time(&format!("list {count}"), &mut || {
            ws.send(BOOKMARK, BOOKMARK, answer.clone());
        });
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        assert!(
            text(&ws, BOOKMARK).matches("ui-version").count() >= count,
            "a row for each"
        );
    }
}

/// What thirty saved UIs with pictures cost: opening them, a key of their
/// search, and a chat's update while they show:
/// `cargo test --release -p moonframe-core saved_uis_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn saved_uis_cost() {
    use std::time::{Duration, Instant};
    let user = folder();
    write(user.path(), "mods/window-1/main.luau", MONTH);
    let mut ws = launch(user.path(), &Memory::default());
    show(&mut ws);
    settle(&mut ws);
    let sketch = ws.window_sketch("window-1", Some("shown")).unwrap();
    let list = (0..30).map(|id| {
        map([
            ("id", format!("saved-{id}").into()),
            ("name", format!("Month {id}").into()),
            ("from", "Make it a calendar".into()),
            ("sketch", sketch.clone()),
        ])
    });
    let answer = map([
        ("action", "list_ui".into()),
        ("ok", true.into()),
        ("list", Data::List(list.collect())),
    ]);
    let (mut opens, mut keys, mut updates) = (Vec::new(), Vec::new(), Vec::new());
    for run in 0..60 {
        let started = Instant::now();
        ws.send(SHELL, SHELL, "show-saved".into());
        ws.send(SAVED, SAVED, answer.clone());
        opens.push(started.elapsed());
        let typed = if run % 2 == 0 {
            "m"
        } else {
            "month 1"
        };
        let query = map([("msg", "query".into()), ("value", typed.into())]);
        let started = Instant::now();
        ws.send(SAVED, SAVED, query);
        keys.push(started.elapsed());
        let status = if run % 2 == 0 {
            "working"
        } else {
            "idle"
        };
        let started = Instant::now();
        publish(&mut ws, "v2", status);
        updates.push(started.elapsed());
        assert!(text(&ws, SAVED).contains("Month 1"));
        ws.send(SHELL, SHELL, "history".into());
        settle(&mut ws);
    }
    for (what, mut times) in [("open", opens), ("a key", keys), ("an update", updates)] {
        times.sort();
        let at = |part: usize| -> Duration { times[times.len() * part / 100] };
        // The best says the most on a busy computer.
        println!("{what}: best {:?} p50 {:?} p95 {:?}", at(0), at(50), at(95));
    }
}

/// An agent wrote it, as it does a chat's window: it gets the list of chats,
/// and nothing said in them.
#[test]
fn a_saved_ui_reads_nothing_said_in_the_chats() {
    let settings = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../apps/simple/providers/chat/provider.toml");
    let settings = fs::read_to_string(settings).unwrap();
    let named = settings
        .lines()
        .find_map(|line| line.strip_prefix("list_only = "))
        .unwrap();
    let named = named.split('"').skip(1).step_by(2).map(Data::from);
    let user = folder();
    write(
        user.path(),
        "mods/saved-1/main.luau",
        r#"return mod { view = function(_, app)
          local chat = app.chat.chats[1]
          return ui.text(`{chat.view.title} rows {chat.view.rows ~= nil} saved {app.chat.saved ~= nil}`)
        end }"#,
    );
    let mut ws = launch(user.path(), &Memory::default());
    let view = map([
        ("title", "Runs".into()),
        ("rows", Data::List(vec!["said".into()])),
    ]);
    let chat = map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-1".into()),
        ("view", view),
    ]);
    let saved = map([("id", "saved-1".into()), ("name", "Runs".into())]);
    ws.set_host(
        "chat",
        map([
            ("chats", Data::List(vec![chat])),
            ("list_only_mods", Data::List(named.collect())),
            ("saved", Data::List(vec![saved])),
        ]),
    );
    ws.send(SHELL, SHELL, map([("open_ui", "saved-1".into())]));
    let view = format!("{:?}", ws.slot("saved-1#shown").unwrap().view());
    assert!(view.contains("Runs rows false saved false"), "{view}");
}

#[test]
fn share_from_a_saved_card_never_asks_for_a_live_window_or_chat() {
    const SHARE: &str = "shell/apps-page#apps/saved-uis#saved/share-ui#saved-1";
    let user = folder();
    let mut ws = launch(user.path(), &Memory::default());
    ws.send(SHELL, SHELL, "show-saved".into());
    settle(&mut ws);
    let card = map([
        ("id", "saved-1".into()),
        ("name", "My/day".into()),
        ("updated", "123".into()),
        ("missing_board", true.into()),
    ]);
    ws.send(
        SAVED,
        SAVED,
        map([
            ("action", "list_ui".into()),
            ("list", Data::List(vec![card])),
        ]),
    );
    ws.send(SAVED, SAVED, map([("menu", "saved-1".into())]));
    ws.send(SAVED, SAVED, map([("act", "share".into())]));
    assert!(text(&ws, SHARE).contains("Your chat stays private"));
    assert!(text(&ws, SHARE).contains("APP.md"));
    assert!(text(&ws, SHARE).contains("leave out shared diagram contents"));
    let picked = map([("picked", true.into()), ("path", "/out/day.simple".into())]);
    ws.send(SHARE, SHARE, picked.clone());
    assert!(settle(&mut ws).is_empty());
    ws.send(SHARE, SHARE, "save".into());
    let requests = ws.take_requests();
    let [(_, Request::Pick(pick))] = &requests[..] else {
        panic!("{requests:?}");
    };
    assert_eq!(pick.name.as_deref(), Some("My day.simple"));
    ws.send(SHARE, SHARE, map([("picked", true.into())]));
    assert!(settle(&mut ws).is_empty());
    ws.send(SHARE, SHARE, "save".into());
    ws.take_requests();
    ws.send(SHARE, SHARE, picked);
    assert!(ws.take_requests().is_empty());
    let messages = settle(&mut ws);
    let send = find(&messages, "send_ui");
    assert_eq!(send.get("send_ui"), Some(&"saved-1".into()));
    assert_eq!(send.get("updated"), Some(&"123".into()));
    assert_eq!(send.get("to"), Some(&"/out/day.simple".into()));
    assert!(send.get("state").is_none() && send.get("send_copy").is_none());
    ws.send(
        SHARE,
        SHARE,
        map([
            ("action", "send_ui".into()),
            ("reply", "save".into()),
            ("ok", false.into()),
            ("error", "No space".into()),
        ]),
    );
    assert!(text(&ws, SHARE).contains("No space"));
    ws.send(SHARE, SHARE, "share".into());
    let messages = settle(&mut ws);
    assert!(find(&messages, "send_ui").get("to").is_none());
    let reply = map([
        ("action", "send_ui".into()),
        ("reply", "share".into()),
        ("ok", true.into()),
        ("path", "/cache/day.simple".into()),
    ]);
    ws.send(SHARE, SHARE, reply.clone());
    assert!(matches!(&ws.take_requests()[..], [(_, Request::Share(_))]));
    ws.send(SHARE, SHARE, reply);
    assert!(ws.take_requests().is_empty());
    ws.send(SHARE, SHARE, "dismiss".into());
    assert!(ws.slot(SHARE).is_none());
}

#[test]
fn a_received_ui_has_no_chat_pane_and_stays_confined() {
    let user = folder();
    let copy = tempfile::tempdir().unwrap();
    write(
        copy.path(),
        "window/main.luau",
        r#"return mod {
        init = function(previous) return previous or { count = 0 } end,
        view = function(state, app, props)
            return ui.text(`alone {tostring(props and props.alone)} chat {tostring(app.chat)} count {state.count}`)
        end,
    }"#,
    );
    write(
        copy.path(),
        "state.json",
        r##"{ "#shown": { "count": 7 } }"##,
    );
    let entries = crate::entries::Entries::default();
    entries
        .add_received("snapshot", copy.path().join("window"))
        .unwrap();
    let mut ws = Workspace::open(entries.apply(roots(user.path())), false);
    let item = map([
        ("id", "snapshot".into()),
        ("title", "Calendar".into()),
        ("window", true.into()),
        ("messages", Data::List(vec![])),
    ]);
    ws.set_host("chat", map([("copies", Data::List(vec![item]))]));
    // "Show Only the Chat" can already be set or invoked while the copy is open.
    ws.send(SHELL, SHELL, "alone".into());
    ws.send(SHELL, SHELL, map([("copy", "snapshot".into())]));
    let check = |ws: &Workspace| {
        let visible = ws.drawn_text(&crate::TextOf::Mod(SHELL.into())).unwrap();
        assert!(visible.contains("alone true chat nil count 7"), "{visible}");
        assert!(!visible.contains("A copy someone sent"));
        assert!(!text(ws, SHELL).contains("Show the window again"));
    };
    check(&ws);
    for command in ["alone", "alone", "show-window", "hide-window"] {
        ws.send(SHELL, SHELL, command.into());
        check(&ws);
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
