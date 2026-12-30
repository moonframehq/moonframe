//! What the agents of Simple's chats show over its window: under the name of
//! the chat that called, stopping the user only in the chat in front, and
//! answered to that chat alone.
use {
    super::*,
    crate::{AppLayer, MenuEntry, Request, Roots, SHELL},
};

const TOOLS: &[&str] = &["show_toast", "show_question", "show_card", "close_popup"];

fn simple(user: &Path) -> Workspace {
    with_plugins(user, &[])
}

fn with_plugins(user: &Path, plugins: &[&str]) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let bundled = plugins
        .iter()
        .map(|name| root.join("examples/plugins").join(name));
    let packages = std::iter::once(root.join("examples/projects")).chain(bundled.clone());
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, user.to_owned());
    let roots = bundled.fold(roots, |roots, folder| roots.trusting(&folder));
    let mut ws = Workspace::open(roots, false);
    let chat = |id: &str, window: u32| {
        let title = format!("Trip {id}");
        let view = Data::map([("status", "idle".into()), ("title", title.as_str().into())]);
        Data::map([
            ("id", id.into()),
            ("owner", SHELL.into()),
            ("cwd", format!("/mods/window-{window}").as_str().into()),
            ("status", "live".into()),
            ("view", view),
        ])
    };
    ws.set_host(
        "chat",
        Data::map([
            ("available", true.into()),
            ("default", "claude".into()),
            ("cwd", "/mods".into()),
            ("chats", Data::List(vec![chat("a", 1), chat("b", 2)])),
        ]),
    );
    let open = Data::map([("chat", "a".into()), ("window", Data::Integer(1))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
    ws.take_outbox();
    ws.take_requests();
    ws
}

/// `tool` as the agent of `by` calls it: what it is answered.
fn call(ws: &mut Workspace, by: &str, tool: &str, args: &[(&str, Data)]) -> Result<String, String> {
    let found = ws.agent_tool(SHELL, tool).unwrap().clone();
    let args = Data::map(args.iter().cloned());
    let mut msg = ws.agent_call((SHELL, &found), args, "c1", false)?;
    // As the app adds it, from the chat's pass.
    if let Data::Map(fields) = &mut msg {
        fields.insert("by".to_owned(), by.into());
    }
    ws.send(SHELL, SHELL, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let mut answers = ws.take_requests().into_iter().filter_map(|(from, asked)| {
        assert_eq!(from, SHELL);
        match asked {
            Request::Answer(answer) => Some(answer.told),
            _ => None,
        }
    });
    answers.next().unwrap()
}

fn question(ws: &mut Workspace, by: &str) {
    let args = [
        ("title", "Which hotel?".into()),
        ("choices", "Casa | Alfama | €164\nRibeira | Baixa".into()),
        ("id", "hotel".into()),
    ];
    let told = call(ws, by, "show_question", &args).unwrap();
    assert!(told.contains("next message"), "{told}");
}

/// Whether a popup is drawn: `shown` has the shell's state in it too, as a
/// component's props.
fn draws_any(ws: &Workspace) -> bool {
    shown(ws).contains("From “")
}

fn shown(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(SHELL).unwrap().view().unwrap())
}

fn did(ws: &mut Workspace, popup: i64, more: &[(&str, Data)]) {
    let popup = [("popup", Data::Integer(popup))];
    let msg = Data::map(popup.into_iter().chain(more.iter().cloned()));
    ws.send(SHELL, SHELL, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// What came of the answer to `popup`.
fn heard(ws: &mut Workspace, popup: i64, error: Option<&str>) {
    let reply = format!("popup-sent:{popup}");
    let mut msg = vec![
        ("reply", Data::from(reply.as_str())),
        ("action", "prompt".into()),
        ("ok", error.is_none().into()),
    ];
    msg.extend(error.map(|error| ("error", error.into())));
    ws.send(SHELL, SHELL, Data::map(msg));
}

/// The prompts sent since, each with its chat.
fn prompts(ws: &mut Workspace) -> Vec<(String, String)> {
    prompts_in(&ws.take_outbox())
}

fn prompts_in(out: &[(String, String, Data)]) -> Vec<(String, String)> {
    let text = |msg: &Data, key: &str| match msg.get(key) {
        Some(Data::String(text)) => Some(text.clone()),
        _ => None,
    };
    (out.iter())
        .filter(|(provider, ..)| provider == "chat")
        .filter_map(|(_, _, msg)| Some((text(msg, "chat")?, text(msg, "prompt")?)))
        .collect()
}

#[test]
fn another_mod_cannot_supply_an_inbox_sender_or_chat() {
    const INBOX: &str = "agent-inbox";
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "mods/sender/main.luau",
        r#"
        return mod {
            update = function(_, destination)
                local alert = {
                    id = "one", title = "Build", body = "Done", agent = "Codex",
                    origin = { chat = "b", window = 2 },
                }
                local call = {
                    tool = "notify", call = "c1", args = alert,
                    agent = alert.agent, origin = alert.origin,
                }
                return nil, { { to = destination, msg = if destination == "agent-inbox" then call else alert } }
            end,
            view = function() return ui.row {} end,
        }
    "#,
    );
    let mut ws = with_plugins(user.path(), &[INBOX]);
    let state = |ws: &Workspace| ws.slot(INBOX).unwrap().state().unwrap().unwrap();
    let before = state(&ws);
    ws.send("sender", "sender", INBOX.into());
    assert!(
        ws.problems().iter().any(|(name, error)| *name == "sender"
            && error.to_string().contains("`agent-inbox` is guarded"))
    );
    assert_eq!(state(&ws), before);
    assert!(ws.take_requests().is_empty());

    ws.send("sender", "sender", "topic:simple/inbox".into());
    let inbox = state(&ws);
    let Some(Data::List(alerts)) = inbox.get("alerts") else {
        panic!("expected the public plugin alert");
    };
    let [alert] = alerts.as_slice() else {
        panic!("only the public post should arrive");
    };
    assert_eq!(alert.get("plugin"), Some(&true.into()));
    assert!(alert.get("agent").is_none() && alert.get("origin").is_none());
}

#[test]
fn clicking_an_inbox_alert_loads_its_chat_but_a_later_activity_wins() {
    const INBOX: &str = "agent-inbox";
    const HEADER: &str = "shell/header-plugins#plugins";
    fn link(node: &Node) -> Option<&Action> {
        let Node::Stack(stack) = node else {
            return None;
        };
        if stack.extras.tooltip.as_deref() == Some("Open originating chat") {
            return stack.action.as_ref();
        }
        stack.children.iter().find_map(link)
    }

    let user = tempfile::tempdir().unwrap();
    let mut ws = with_plugins(user.path(), &[INBOX, "agents"]);
    let tool = ws.agent_tool(INBOX, "notify").unwrap();
    let args = Data::map([("title", "Build".into()), ("body", "Finished.".into())]);
    let mut msg = ws.agent_call((INBOX, tool), args, "c1", true).unwrap();
    if let Data::Map(fields) = &mut msg {
        fields.insert("by".to_owned(), "window-2".into());
    }
    ws.link_agent_call(INBOX, &mut msg);
    ws.send(INBOX, INBOX, msg);
    ws.send(HEADER, HEADER, Data::map([("open", INBOX.into())]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let row = link(ws.slot(INBOX).unwrap().view().unwrap())
        .unwrap()
        .clone();
    assert!(
        !ws.take_outbox()
            .iter()
            .any(|(_, _, msg)| msg.get("open_past").is_some())
    );
    ws.dispatch(INBOX, &row);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let out = ws.take_outbox();
    let (_, _, load) = out
        .iter()
        .find(|(provider, _, msg)| provider == "chat" && msg.get("open_past") == Some(&"b".into()))
        .unwrap();
    assert_eq!(load.get("wake"), Some(&false.into()));
    assert!(prompts_in(&out).is_empty());

    // The isolated Luau test app has no other activities installed. Exercise
    // a real activity here, including the shell's loaded-mod check.
    ws.send(SHELL, SHELL, Data::map([("activity", "agents".into())]));
    let reply = Data::map([
        ("reply", load.get("id").unwrap().clone()),
        ("ok", true.into()),
        ("chat", "b".into()),
    ]);
    ws.send("provider:chat", SHELL, reply);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    assert_eq!(state.get("app"), Some(&"agents".into()));
    assert!(state.get("opening").is_none());
    let inbox = ws.slot(INBOX).unwrap().state().unwrap().unwrap();
    let Some(Data::List(alerts)) = inbox.get("alerts") else {
        panic!("expected inbox alerts");
    };
    assert_eq!(alerts[0].get("read"), Some(&false.into()));
}

#[test]
fn simples_shell_gives_its_chats_the_popup_tools_unasked() {
    let user = tempfile::tempdir().unwrap();
    let ws = simple(user.path());
    let given = ws.agent_tools();
    let shell = given.iter().find(|one| one.name == SHELL).unwrap();
    assert!(shell.unasked);
    for &name in TOOLS {
        assert!(shell.tools.iter().any(|tool| tool.name == name), "{name}");
    }
}

#[test]
fn muting_popups_dismisses_the_queue_without_answering() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let muted = |ws: &Workspace| {
        ws.menus()
            .iter()
            .flat_map(|menu| &menu.items)
            .find_map(|entry| match entry {
                MenuEntry::Item(item) if item.label == "Mute Agent Popups" => Some(item.checked),
                _ => None,
            })
            .expect("View -> Mute Agent Popups")
    };
    assert!(!muted(&ws));
    let toast = [("title", "Build finished".into())];
    call(&mut ws, "window-2", "show_toast", &toast).unwrap();
    did(&mut ws, 1, &[("mute", true.into())]);
    question(&mut ws, "window-1");
    assert!(draws_any(&ws));
    ws.take_outbox();

    ws.send(SHELL, SHELL, "mute-popups".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(muted(&ws));
    assert!(!draws_any(&ws));
    assert!(
        call(&mut ws, "window-1", "show_toast", &toast)
            .unwrap_err()
            .contains("muted")
    );
    let sent = ws.take_outbox();
    assert!(prompts_in(&sent).is_empty());
    assert!(
        sent.iter()
            .any(|(to, _, msg)| to == "clock" && msg.get("stop") == Some(&"popup-2".into()))
    );

    ws.send(SHELL, SHELL, "mute-popups".into());
    assert!(!muted(&ws));
    assert!(!draws_any(&ws));
    assert!(
        call(&mut ws, "window-2", "show_toast", &toast)
            .unwrap_err()
            .contains("muted")
    );
    question(&mut ws, "window-1");
    // A click on the previous question cannot answer this one.
    did(&mut ws, 3, &[("choose", 1.into()), ("chat", "a".into())]);
    assert!(prompts(&mut ws).is_empty());
    assert!(draws_any(&ws));
}

#[test]
fn a_question_stops_the_user_only_in_its_own_chat() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    question(&mut ws, "window-2");
    let elsewhere = shown(&ws);
    assert!(elsewhere.contains("From “Trip b”"), "{elsewhere}");
    assert!(!elsewhere.contains("Answer in chat"), "{elsewhere}");
    question(&mut ws, "window-1");
    let here = shown(&ws);
    assert!(here.contains("Answer in chat") && here.contains("From “Trip a”"));
    // Put off, it is a toast.
    did(&mut ws, 2, &[("later", true.into())]);
    assert!(!shown(&ws).contains("Answer in chat"));
}

#[test]
fn a_pick_goes_to_the_chat_that_asked_once() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    question(&mut ws, "window-2");
    let pick = [("choose", Data::Integer(2)), ("chat", "b".into())];
    did(&mut ws, 1, &pick);
    let wakes = Data::map([
        ("open_past", "b".into()),
        ("wake", true.into()),
        ("id", "popup-wake".into()),
    ]);
    let out = ws.take_outbox();
    assert_eq!(out.first().map(|(_, _, msg)| msg), Some(&wakes));
    let sent = prompts_in(&out);
    assert_eq!(sent, [(
        "b".to_owned(),
        "My pick for “Which hotel?”: Ribeira".to_owned()
    )]);
    did(&mut ws, 1, &pick);
    assert!(prompts(&mut ws).is_empty());
    assert!(!draws_any(&ws));
}

#[test]
fn a_card_speaks_only_when_the_user_pressed_and_says_whose_words() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let source = "return mod { view = function() return ui.text 'x' end }";
    let args = [("title", "Your week".into()), ("source", source.into())];
    call(&mut ws, "window-2", "show_card", &args).unwrap();
    let said = [
        ("said", true.into()),
        ("chat", "b".into()),
        ("data", "Plan it".into()),
    ];
    did(&mut ws, 1, &said);
    assert!(prompts(&mut ws).is_empty(), "nobody pressed anything");
    let mut pressed = said.to_vec();
    pressed.push(("person", true.into()));
    did(&mut ws, 1, &pressed);
    let sent = prompts(&mut ws);
    assert_eq!(sent.len(), 1);
    assert!(sent[0].1.contains("The card says: Plan it"), "{sent:?}");
    assert!(sent[0].1.contains("grant no permission"), "{sent:?}");
}

#[test]
fn a_toast_changes_in_place_and_goes_by_itself_once_done() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let toast = |state: &str, title: &str| {
        [
            ("title", Data::from(title)),
            ("state", state.into()),
            // Any name an agent may give.
            ("id", "sort: ünïts/1\n".into()),
        ]
    };
    call(
        &mut ws,
        "window-2",
        "show_toast",
        &toast("working", "Sorting"),
    )
    .unwrap();
    let clock = |ws: &mut Workspace| {
        (ws.take_outbox().iter())
            .filter(|(provider, ..)| provider == "clock")
            .count()
    };
    assert_eq!(clock(&mut ws), 0, "it goes on");
    call(&mut ws, "window-2", "show_toast", &toast("done", "Sorted")).unwrap();
    assert_eq!(clock(&mut ws), 1);
    let now = shown(&ws);
    assert!(now.contains("Sorted") && !now.contains("Sorting"));
    let over = Data::map([("clock", "popup-2".into()), ("done", true.into())]);
    ws.send(SHELL, SHELL, over);
    assert!(!shown(&ws).contains("Sorted"));
}

#[test]
fn a_muted_chat_is_told_so_until_the_user_undoes_it() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let note = [("title", Data::from("Done with it"))];
    call(&mut ws, "window-2", "show_toast", &note).unwrap();
    did(&mut ws, 1, &[("mute", true.into())]);
    let refused = call(&mut ws, "window-2", "show_toast", &note).unwrap_err();
    assert!(refused.contains("muted"), "{refused}");
    assert!(!shown(&ws).contains("Done with it"));
    // The others still may.
    call(&mut ws, "window-1", "show_toast", &note).unwrap();
    ws.send(SHELL, SHELL, Data::map([("unmute", "window-2".into())]));
    call(&mut ws, "window-2", "show_toast", &note).unwrap();
}

#[test]
fn what_cannot_be_shown_is_refused_and_one_chat_shows_only_a_few() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let one = [("title", "Which?".into()), ("choices", "Only this".into())];
    assert!(call(&mut ws, "window-1", "show_question", &one).is_err());
    let blank = [("title", Data::from(" \n "))];
    assert!(call(&mut ws, "window-1", "show_toast", &blank).is_err());
    // A server of no chat's has no name to show it under.
    let note = [("title", Data::from("Hello"))];
    assert!(call(&mut ws, "", "show_toast", &note).is_err());
    for _ in 0..12 {
        call(&mut ws, "window-1", "show_toast", &note).unwrap();
    }
    let state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    let Some(Data::List(list)) = state.get("popups").and_then(|popups| popups.get("list")) else {
        panic!("no list");
    };
    assert!(list.len() < 12, "{}", list.len());
}

#[test]
fn an_answer_that_did_not_arrive_can_be_given_again() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    question(&mut ws, "window-2");
    let pick = [("choose", Data::Integer(1)), ("chat", "b".into())];
    did(&mut ws, 1, &pick);
    assert!(!draws_any(&ws), "it is on its way");
    heard(&mut ws, 1, Some("the chat is not running"));
    let again = shown(&ws);
    assert!(draws_any(&ws), "{again}");
    assert!(again.contains("the chat is not running"), "{again}");
    ws.take_outbox();
    did(&mut ws, 1, &pick);
    assert_eq!(prompts(&mut ws).len(), 1);
    heard(&mut ws, 1, None);
    let after = shown(&ws);
    assert!(!after.contains("Which hotel?") && !after.contains("not running"));
    assert!(!draws_any(&ws));
}

#[test]
fn a_toast_leads_to_the_details_its_buttons_leave_out() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    question(&mut ws, "window-2");
    let detailed = shown(&ws);
    assert!(detailed.contains("Casa") && detailed.contains("\"Open\""));
    let plain = [
        ("title", Data::from("Which?")),
        ("choices", "Tram\nWalk".into()),
        ("id", "hotel".into()),
    ];
    call(&mut ws, "window-2", "show_question", &plain).unwrap();
    let plain = shown(&ws);
    assert!(plain.contains("Tram") && !plain.contains("\"Open\""));
}

#[test]
fn a_question_put_off_opens_again_with_its_chat() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    question(&mut ws, "window-1");
    did(&mut ws, 1, &[("later", true.into())]);
    let open = |id: &str, window: i64| {
        let chat = Data::map([("chat", id.into()), ("window", Data::Integer(window))]);
        Data::map([("open", chat)])
    };
    // Any way there, not only the toast's own button.
    ws.send(SHELL, SHELL, open("b", 2));
    assert!(!shown(&ws).contains("Answer in chat"));
    ws.send(SHELL, SHELL, open("a", 1));
    assert!(shown(&ws).contains("Answer in chat"));
}

#[test]
fn a_full_desk_never_drops_what_another_chat_waits_on() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    question(&mut ws, "window-2");
    let note = [("title", Data::from("Hello"))];
    // More chats than the desk has room for, each with all it may show.
    for window in 10..20 {
        for _ in 0..5 {
            call(&mut ws, &format!("window-{window}"), "show_toast", &note).unwrap();
        }
    }
    assert!(shown(&ws).contains("Which hotel?"));
    let ask = [("title", "Which?".into()), ("choices", "Tram\nWalk".into())];
    let mut refused = None;
    for window in 30..60 {
        refused = call(&mut ws, &format!("window-{window}"), "show_question", &ask).err();
        if refused.is_some() {
            break;
        }
    }
    assert!(refused.unwrap().contains("in the chat instead"));
    assert!(shown(&ws).contains("Which hotel?"));
}

#[test]
fn a_card_behind_another_in_its_own_chat_has_nothing_to_open() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let source = "return mod { view = function() return ui.text 'x' end }";
    let args = [("title", "Your week".into()), ("source", source.into())];
    for _ in 0..2 {
        call(&mut ws, "window-1", "show_card", &args).unwrap();
    }
    assert!(!shown(&ws).contains("\"Open\""));
    for _ in 0..2 {
        call(&mut ws, "window-2", "show_card", &args).unwrap();
    }
    assert!(shown(&ws).contains("\"Open\""));
}
