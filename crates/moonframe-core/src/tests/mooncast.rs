//! The launcher's shell (`apps/mooncast`), with the data its providers share.
use {
    super::*,
    crate::{AppLayer, Roots, TextOf},
};

const SECRET: &str = "swordfish";

/// Offers a row without `copy`, and shows what it gets of the clipboard.
const PLUGIN: &str = "return mod {
    subscribe = { 'launcher/query', 'provider/*' },
    init = function() return { ran = 'nothing', heard = '' } end,
    update = function(state, msg)
        if msg.topic == 'launcher/query' then
            local query = msg.value.text
            local rows = {}
            for at = 1, 3 do rows[at] = { id = `row-{at}`, title = `Row {at}` } end
            return state, { { to = 'topic:launcher/rows/offers', msg = { query = query, rows = rows } } }
        elseif msg.topic then
            state.heard ..= msg.topic
        elseif msg.run then
            state.ran = msg.run
        end
    end,
    view = function(state, app)
        return ui.text(`ran {state.ran}, heard {state.heard}, {app.index and app.index.clips}`)
    end,
}";

fn map<const N: usize>(fields: [(&str, Data); N]) -> Data {
    Data::map(fields)
}

/// `app.index`, searched for `query`, its clipboard for `clip_query`.
fn index(query: &str, clip_query: &str, clips: &[(i64, &str)]) -> Data {
    let apps = (0..7).map(|at| {
        map([
            ("id", format!("/A/{at}.app").as_str().into()),
            ("title", format!("App {at}").as_str().into()),
        ])
    });
    let clips = clips.iter().map(|(id, text)| {
        map([
            ("id", Data::Integer(*id)),
            ("title", (*text).into()),
            ("text", (*text).into()),
            ("ago", "now".into()),
            ("characters", Data::Integer(9)),
        ])
    });
    map([
        ("private", true.into()),
        ("query", query.into()),
        ("clip_query", clip_query.into()),
        ("rows", Data::List(apps.collect())),
        ("top", Data::List(Vec::new())),
        ("clips", Data::List(clips.collect())),
    ])
}

struct Launcher {
    ws: Workspace,
    memory: Memory,
    _dir: tempfile::TempDir,
}

impl Launcher {
    fn open() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let plugin = dir.path().join("offers");
        write(&plugin, "mods/offers/main.luau", PLUGIN);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let app = AppLayer {
            path: root.join("apps/mooncast/app"),
            keep: Vec::new(),
        };
        let user = dir.path().join("user");
        let roots = Roots::profile(root.join("app"), [plugin], Some(app), None, user);
        let memory = Memory::default();
        let mut ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
        ws.set_host(
            "window",
            map([("platform", "macos".into()), ("active", true.into())]),
        );
        ws.set_host("index", index("", "", &[(1, SECRET)]));
        ws.take_outbox();
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        Self {
            ws,
            memory,
            _dir: dir,
        }
    }

    fn send(&mut self, msg: Data) {
        self.ws.send(SHELL, SHELL, msg);
    }

    fn typed(&mut self, text: &str) {
        self.send(map([("msg", "typed".into()), ("value", text.into())]));
    }

    fn press(&mut self, key: &str) {
        self.send(map([("msg", key.into())]));
    }

    /// What was sent to the providers since the last look.
    fn sent(&mut self) -> String {
        format!("{:?}", self.ws.take_outbox())
    }

    fn drawn(&self, name: &str) -> String {
        self.ws.drawn_text(&TextOf::Mod(name.to_owned())).unwrap()
    }

    fn in_clips(&mut self) {
        self.typed("clipboard");
        self.ws
            .set_host("index", index("clipboard", "", &[(1, SECRET)]));
        // The plugin's three rows, and the apps', come first.
        for _ in 0..6 {
            self.press("down");
        }
        self.press("enter");
        assert!(
            self.drawn(SHELL).contains("Kept in memory"),
            "{}",
            self.drawn(SHELL)
        );
        self.sent();
    }
}

#[test]
fn return_waits_for_the_clips_of_what_is_typed() {
    let mut launcher = Launcher::open();
    launcher.in_clips();
    launcher.typed("other");
    launcher.press("enter");
    let sent = launcher.sent();
    assert!(!sent.contains("copy_clip"), "{sent}");
    launcher
        .ws
        .set_host("index", index("clipboard", "other", &[(2, "the other")]));
    let sent = launcher.sent();
    assert!(
        sent.contains("copy_clip") && sent.contains("Integer(2)"),
        "{sent}"
    );
}

#[test]
fn the_commands_keep_their_place() {
    let mut launcher = Launcher::open();
    launcher.typed("clipboard");
    launcher
        .ws
        .set_host("index", index("clipboard", "", &[(1, SECRET)]));
    let drawn = launcher.drawn(SHELL);
    for row in ["Row 3", "App 0", "Clipboard History", "Ask “clipboard”"] {
        assert!(drawn.contains(row), "{row}: {drawn}");
    }
}

#[test]
fn a_plugin_is_told_the_id_it_gave_and_nothing_private() {
    let mut launcher = Launcher::open();
    launcher.typed("sum");
    launcher
        .ws
        .set_host("index", index("sum", "", &[(1, SECRET)]));
    launcher.press("down");
    launcher.press("enter");
    assert_eq!(
        launcher.drawn("offers"),
        "ran row-2, heard provider/window, nil"
    );
    let shell = TextOf::Mod(SHELL.to_owned());
    assert_eq!(launcher.ws.drawn_text_for("offers", &shell).unwrap(), "");
}

#[test]
fn an_answer_names_the_question_it_was_shown_for() {
    let mut launcher = Launcher::open();
    launcher.typed("why?");
    launcher.press("tab");
    launcher.send(map([
        ("reply", "ask-1".into()),
        ("action", "start".into()),
        ("ok", true.into()),
        ("run", "run-1".into()),
    ]));
    let option = map([
        ("id", "yes".into()),
        ("name", "Allow".into()),
        ("kind", "allow_once".into()),
    ]);
    let question = map([
        ("id", Data::Integer(7)),
        ("title", "Search".into()),
        ("options", Data::List(vec![option])),
    ]);
    let run = map([
        ("id", "run-1".into()),
        ("text", "why?".into()),
        ("status", "waiting".into()),
        ("question", question),
    ]);
    let runs = Data::List(vec![run]);
    launcher
        .ws
        .set_host("acp", map([("private", true.into()), ("runs", runs)]));
    launcher.sent();
    let view = format!("{:?}", launcher.ws.slot(SHELL).unwrap().view());
    assert!(view.contains(r#""question": Integer(7)"#), "{view}");
}

/// The agent's answer to question `id`: it runs as `run`.
fn started(id: &str, run: &str) -> Data {
    map([
        ("reply", id.into()),
        ("action", "start".into()),
        ("ok", true.into()),
        ("run", run.into()),
    ])
}

/// Its answer shows nowhere then, nor what it asks before it goes on.
#[test]
fn an_agent_that_is_left_is_stopped() {
    let mut launcher = Launcher::open();
    let cancels = |sent: &str, run: &str| sent.contains(&format!("\"cancel\": String(\"{run}\")"));
    launcher.typed("why?");
    launcher.press("tab");
    launcher.typed("and how?");
    launcher.press("enter");
    launcher.sent();
    // The first started late: another was asked by then.
    launcher.send(started("ask-1", "run-1"));
    let sent = launcher.sent();
    assert!(cancels(&sent, "run-1"), "{sent}");
    launcher.send(started("ask-2", "run-2"));
    let sent = launcher.sent();
    assert!(!sent.contains("cancel"), "{sent}");
    launcher.typed("again");
    launcher.press("enter");
    let sent = launcher.sent();
    assert!(cancels(&sent, "run-2"), "{sent}");
    // Escape before the third started.
    launcher.press("escape");
    launcher.sent();
    launcher.send(started("ask-3", "run-3"));
    let sent = launcher.sent();
    assert!(cancels(&sent, "run-3"), "{sent}");
}

/// `app.tools` with one tool, and what a call of it came to.
fn tools(listed: bool, call: Option<&str>, error: Option<&str>) -> Data {
    let tool = map([
        ("name", "a__find".into()),
        ("server", "a".into()),
        ("title", "Find".into()),
        ("detail", "".into()),
        ("fields", Data::List(Vec::new())),
    ]);
    let call = call.map(|text| {
        map([
            ("name", "a__find".into()),
            ("state", "failed".into()),
            ("text", text.into()),
        ])
    });
    map([
        ("private", true.into()),
        (
            "state",
            if listed {
                "ready"
            } else {
                "failed"
            }
            .into(),
        ),
        ("error", error.map_or(Data::Nil, Data::from)),
        (
            "tools",
            Data::List(if listed {
                vec![tool]
            } else {
                Vec::new()
            }),
        ),
        ("call", call.unwrap_or(Data::Nil)),
    ])
}

#[test]
fn a_picked_row_stays_picked_as_others_come() {
    let mut launcher = Launcher::open();
    launcher.typed("find");
    let mut none = index("find", "", &[]);
    if let Data::Map(fields) = &mut none {
        fields.insert("rows".into(), Data::List(Vec::new()));
    }
    launcher.ws.set_host("index", none);
    // Past the plugin's three rows, to the question.
    for _ in 0..3 {
        launcher.press("down");
    }
    launcher.ws.set_host("tools", tools(true, None, None));
    assert!(launcher.drawn(SHELL).contains("Find"));
    launcher.sent();
    launcher.press("enter");
    let sent = launcher.sent();
    assert!(sent.contains("ask-1"), "{sent}");
}

/// Three rows of a plugin's and seven apps match as well.
#[test]
fn a_tool_that_matches_always_shows() {
    let mut launcher = Launcher::open();
    launcher.typed("find");
    launcher.ws.set_host("index", index("find", "", &[]));
    launcher.ws.set_host("tools", tools(true, None, None));
    let drawn = launcher.drawn(SHELL);
    for row in ["Row 3", "App 2", "Find", "Ask “find”"] {
        assert!(drawn.contains(row), "{row}: {drawn}");
    }
    assert!(!drawn.contains("App 3"), "{drawn}");
}

/// `app.tools` after `query`: a tool of two fields, and its call refused.
fn form(query: &str, refused: bool) -> Data {
    let field = |name: &str| {
        map([
            ("name", name.into()),
            ("title", name.into()),
            ("detail", "".into()),
            ("needed", true.into()),
        ])
    };
    let tool = map([
        ("name", "a__find".into()),
        ("server", "a".into()),
        ("title", "Find".into()),
        ("detail", "".into()),
        ("fields", Data::List(vec![field("count"), field("words")])),
    ]);
    let call = map([
        ("name", "a__find".into()),
        ("state", "refused".into()),
        ("field", "count".into()),
        ("text", "Count is not a whole number".into()),
    ]);
    map([
        ("private", true.into()),
        ("state", "ready".into()),
        ("query", query.into()),
        ("tools", Data::List(vec![tool])),
        (
            "call",
            if refused {
                call
            } else {
                Data::Nil
            },
        ),
    ])
}

#[test]
fn a_refused_field_is_typed_again_in_place() {
    let mut launcher = Launcher::open();
    launcher.typed("find");
    launcher.ws.set_host("index", index("find", "", &[]));
    launcher.ws.set_host("tools", form("find", false));
    launcher.send(map([("pick", "a__find".into())]));
    for text in ["three", "red ones"] {
        launcher.typed(text);
        launcher.press("enter");
    }
    launcher.sent();
    launcher.press("enter");
    assert!(launcher.sent().contains("three"));
    launcher.ws.set_host("tools", form("find", true));
    assert!(launcher.sent().contains("cancel"));
    launcher.ws.set_host("tools", form("find", false));
    let drawn = launcher.drawn(SHELL);
    assert!(drawn.contains("Count is not a whole number"), "{drawn}");
    launcher.typed("3");
    let drawn = launcher.drawn(SHELL);
    assert!(!drawn.contains("Count is not"), "{drawn}");
    // The second field still has what was typed, so Return goes past it.
    for _ in 0..3 {
        launcher.press("enter");
    }
    let sent = launcher.sent();
    assert!(
        sent.contains("String(\"3\")") && sent.contains("red ones"),
        "{sent}"
    );
}

#[test]
fn return_waits_for_the_tools_of_what_is_typed() {
    let mut launcher = Launcher::open();
    launcher.ws.set_host("tools", form("", false));
    launcher.typed("find");
    launcher.ws.set_host("index", index("find", "", &[]));
    launcher.sent();
    launcher.press("enter");
    assert_eq!(launcher.sent(), "[]");
    assert_eq!(
        launcher.drawn("offers"),
        "ran nothing, heard provider/window, nil"
    );
    launcher.ws.set_host("tools", form("find", false));
    assert!(launcher.drawn("offers").contains("ran row-1"));
}

/// `app.index` with one row less: the app `id` went.
fn without(mut index: Data, id: &str) -> Data {
    if let Data::Map(fields) = &mut index
        && let Some(Data::List(rows)) = fields.get_mut("rows")
    {
        rows.retain(|row| !format!("{row:?}").contains(id));
    }
    index
}

/// Five apps have room beside the tool: the seventh stays for being picked.
#[test]
fn a_picked_app_is_not_pushed_out() {
    let mut launcher = Launcher::open();
    launcher.typed("find");
    launcher.ws.set_host("index", index("find", "", &[]));
    // Past the plugin's three rows, to the last app there is room for.
    for _ in 0..6 {
        launcher.press("down");
    }
    launcher.ws.set_host("tools", tools(true, None, None));
    let drawn = launcher.drawn(SHELL);
    assert!(drawn.contains("App 3") && drawn.contains("Find"), "{drawn}");
    assert!(!drawn.contains("App 2"), "{drawn}");
    launcher.sent();
    launcher.press("enter");
    let sent = launcher.sent();
    assert!(sent.contains("/A/3.app"), "{sent}");
}

#[test]
fn return_does_nothing_once_the_picked_app_is_gone() {
    let mut launcher = Launcher::open();
    launcher.typed("find");
    launcher.ws.set_host("index", index("find", "", &[]));
    for _ in 0..4 {
        launcher.press("down");
    }
    launcher
        .ws
        .set_host("index", without(index("find", "", &[]), "/A/1.app"));
    launcher.sent();
    launcher.press("enter");
    launcher.send(map([("pick", "/A/1.app".into())]));
    assert_eq!(launcher.sent(), "[]");
    launcher.press("down");
    launcher.press("enter");
    let sent = launcher.sent();
    assert!(!sent.contains("open"), "the first is the plugin's: {sent}");
    launcher.send(map([("pick", "/A/2.app".into())]));
    let sent = launcher.sent();
    assert!(sent.contains("/A/2.app"), "{sent}");
}

#[test]
fn what_went_wrong_with_the_tools_is_said() {
    let mut launcher = Launcher::open();
    launcher.typed("find");
    launcher.ws.set_host("index", index("find", "", &[]));
    launcher
        .ws
        .set_host("tools", tools(false, None, Some("signed out")));
    let drawn = launcher.drawn(SHELL);
    assert!(drawn.contains("MCP tools: signed out"), "{drawn}");

    // The connection ends during a call, and takes the tools with it.
    let mut launcher = Launcher::open();
    launcher.ws.set_host("tools", tools(true, None, None));
    launcher.typed("find");
    let mut none = index("find", "", &[]);
    if let Data::Map(fields) = &mut none {
        fields.insert("rows".into(), Data::List(Vec::new()));
    }
    launcher.ws.set_host("index", none);
    for _ in 0..3 {
        launcher.press("down");
    }
    launcher.press("enter");
    launcher
        .ws
        .set_host("tools", tools(false, Some("it went away"), None));
    let drawn = launcher.drawn(SHELL);
    assert!(drawn.contains("it went away"), "{drawn}");
}

#[test]
fn rows_that_are_no_list_break_nothing() {
    let mut launcher = Launcher::open();
    launcher.typed("sum");
    for rows in ["text".into(), map([("one", true.into())])] {
        let offer = map([("query", "sum".into()), ("rows", rows)]);
        launcher.send(map([
            ("topic", "launcher/rows/offers".into()),
            ("value", offer),
        ]));
        let drawn = launcher.drawn(SHELL);
        assert!(drawn.contains("Ask “sum”"), "{drawn}");
        assert!(!drawn.contains("Row 1"), "{drawn}");
    }
}

#[test]
fn an_agent_that_does_not_start_says_why() {
    let mut launcher = Launcher::open();
    launcher.typed("why?");
    launcher.press("tab");
    assert!(launcher.drawn(SHELL).contains("Starting…"));
    launcher.send(map([
        ("reply", "ask-1".into()),
        ("action", "start".into()),
        ("ok", false.into()),
        ("error", "Claude Code is not installed".into()),
    ]));
    let drawn = launcher.drawn(SHELL);
    assert!(drawn.contains("Claude Code is not installed"), "{drawn}");
    assert!(!drawn.contains("Starting…"), "{drawn}");
}

#[test]
fn what_was_copied_never_reaches_the_disk() {
    let mut launcher = Launcher::open();
    launcher.in_clips();
    assert!(launcher.drawn(SHELL).contains(SECRET));
    launcher.ws.flush();
    let kept = format!("{:?}", launcher.memory.0.borrow().0);
    assert!(!kept.contains(SECRET), "{kept}");
}
