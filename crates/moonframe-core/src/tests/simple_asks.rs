//! Simple's bar over the message box: what another chat's agent asks, to
//! answer without leaving the chat shown.
use {
    super::*,
    crate::{AppLayer, Roots, SHELL},
};

fn simple(user: &Path) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = vec![root.join("examples/projects")];
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, user.to_owned());
    let mut ws = Workspace::open(roots, false);
    ws.take_outbox();
    ws
}

/// A chat of the shell's whose agent asks `question`, or nothing.
fn chat(id: &str, window: u32, question: Option<&str>) -> Data {
    let permissions = question.map_or_else(Vec::new, |text| {
        let choice = |label: &str| Data::map([("label", label.into())]);
        let asked = Data::map([
            ("text", text.into()),
            ("multiple", false.into()),
            (
                "options",
                Data::List(vec![choice("Porto"), choice("Braga")]),
            ),
        ]);
        vec![Data::map([
            ("id", Data::Integer(7)),
            ("title", text.into()),
            ("options", Data::List(Vec::new())),
            ("question", asked),
        ])]
    });
    let view = Data::map([
        ("status", "idle".into()),
        ("title", format!("Trip {id}").as_str().into()),
        ("permissions", Data::List(permissions)),
    ]);
    Data::map([
        ("id", id.into()),
        ("owner", SHELL.into()),
        ("cwd", format!("/mods/window-{window}").as_str().into()),
        ("status", "live".into()),
        ("waiting", question.is_some().into()),
        ("view", view),
    ])
}

fn publish(ws: &mut Workspace, chats: Vec<Data>) {
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("chats", Data::List(chats)),
    ]);
    ws.set_host("chat", service);
    ws.take_outbox();
}

/// What the bar over the message box draws, whichever seat the chat has.
fn words(ws: &Workspace) -> String {
    (1..=3)
        .filter_map(|seat| {
            ws.slot(&format!(
                "shell/agent-chat#talk-{seat}/asks-bar#asks-{seat}"
            ))
        })
        .filter_map(|slot| slot.view().map(|view| format!("{view:?}")))
        .collect()
}

fn presses(node: &Node, label: &str, into: &mut Vec<Action>) {
    let Node::Stack(stack) = node else {
        if let Node::Button(button) = node
            && button.label == label
        {
            into.extend(button.action.clone());
        }
        return;
    };
    for child in &stack.children {
        presses(child, label, into);
    }
}

/// Presses the bar's button `label`, in the chat of `seat`.
fn press(ws: &mut Workspace, seat: u32, label: &str) {
    let bar = format!("shell/agent-chat#talk-{seat}/asks-bar#asks-{seat}");
    let mut found = Vec::new();
    presses(ws.slot(&bar).unwrap().view().unwrap(), label, &mut found);
    assert_eq!(found.len(), 1, "{label}");
    ws.dispatch(&bar, &found[0]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn show(ws: &mut Workspace, id: &str, window: i64) {
    let open = Data::map([("chat", id.into()), ("window", Data::Integer(window))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn current(ws: &Workspace) -> Option<Data> {
    ws.slot(SHELL)
        .unwrap()
        .state()
        .unwrap()
        .unwrap()
        .get("current")
        .cloned()
}

#[test]
fn another_chats_question_shows_over_the_box_and_the_shown_ones_does_not() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let asked = "Stay in Porto, or drive on to Braga?";
    publish(&mut ws, vec![chat("a", 1, None), chat("b", 2, Some(asked))]);
    show(&mut ws, "a", 1);
    let shown = words(&ws);
    assert!(shown.contains("Trip b asks"), "{shown}");
    assert!(shown.contains(asked) && shown.contains("Braga"), "{shown}");
    // A choice answers the chat that asks, as its own view would.
    ws.take_outbox();
    press(&mut ws, 1, "Braga");
    let sent: Vec<_> = (ws.take_outbox().into_iter())
        .filter(|(provider, ..)| provider == "chat")
        .map(|(_, _, msg)| msg)
        .collect();
    let answers = Data::List(vec!["Braga".into()]);
    assert_eq!(sent, [Data::map([
        ("answer", "b".into()),
        ("permission", Data::Integer(7)),
        ("answers", answers),
    ])]);
    // Open shows it.
    press(&mut ws, 1, "Open");
    assert_eq!(current(&ws), Some(Data::Integer(2)));
    show(&mut ws, "a", 1);
    // In the chat that asks, its own view has the question: no bar.
    show(&mut ws, "b", 2);
    assert!(!words(&ws).contains("Trip b asks"));
    // Answered, it is gone.
    publish(&mut ws, vec![chat("a", 1, None), chat("b", 2, None)]);
    show(&mut ws, "a", 1);
    assert!(!words(&ws).contains("asks"));
}

/// A request to act, as its chat's view has it: `tool` is what the call
/// itself says, and `guest` names someone else who wrote it.
fn request(id: &str, window: u32, title: &str, tool: Option<&str>, guest: Option<&str>) -> Data {
    let option = |id: &str, name: &str, kind: &str| {
        Data::map([
            ("id", id.into()),
            ("name", name.into()),
            ("kind", kind.into()),
        ])
    };
    let mut permission = vec![
        ("id", Data::Integer(9)),
        ("title", title.into()),
        (
            "options",
            Data::List(vec![
                option("a", "Allow once", "allow_once"),
                option("r", "Deny", "reject_once"),
            ]),
        ),
    ];
    if let Some(tool) = tool {
        permission.push(("tool", tool.into()));
    }
    if let Some(guest) = guest {
        permission.push(("guest", guest.into()));
        permission.push(("guest_text", "Deploy it now".into()));
    }
    let view = Data::map([
        ("status", "idle".into()),
        ("title", format!("Trip {id}").as_str().into()),
        ("permissions", Data::List(vec![Data::map(permission)])),
    ]);
    Data::map([
        ("id", id.into()),
        ("owner", SHELL.into()),
        ("cwd", format!("/mods/window-{window}").as_str().into()),
        ("status", "live".into()),
        ("waiting", true.into()),
        ("view", view),
    ])
}

#[test]
fn only_a_request_shown_whole_is_allowed_from_the_bar() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    let cases = [
        (None, None, true),
        (Some("rm -rf ~/work && npm install"), None, false),
        (None, Some("Bob via tma"), false),
    ];
    for (tool, guest, allowed) in cases {
        let asking = request("b", 2, "Run npm install", tool, guest);
        publish(&mut ws, vec![chat("a", 1, None), asking]);
        show(&mut ws, "a", 1);
        let shown = words(&ws);
        assert!(shown.contains("Trip b"), "{shown}");
        assert_eq!(
            shown.contains("Allow once"),
            allowed,
            "{tool:?} {guest:?}: {shown}"
        );
        assert!(shown.contains("Open"), "{shown}");
        if guest.is_some() {
            assert!(shown.contains("Deploy it now"), "{shown}");
        }
    }
}

// Four helpers, one new line per helper per second. Time dispatch and
// Luau view construction separately from sleep and GPU presentation.
fn snapshot(n: i64) -> Data {
    let jobs = (0..4)
        .map(|i| {
            Data::map([
                ("id", format!("j{i}").into()),
                ("title", format!("Job {i}").into()),
                ("at", Data::Integer(60)),
                (
                    "line",
                    format!("Update {}", n / 4 + i64::from(i < n % 4)).into(),
                ),
                (
                    "steps",
                    Data::List(vec![Data::map([
                        ("state", "now".into()),
                        ("text", "Build".into()),
                    ])]),
                ),
            ])
        })
        .collect();
    Data::map([(
        "progress_snapshot",
        Data::map([
            ("window", "window-1".into()),
            ("now", Data::Integer(2100)),
            (
                "board",
                Data::map([
                    ("id", "plan".into()),
                    ("title", "Test".into()),
                    ("jobs", Data::List(jobs)),
                ]),
            ),
        ]),
    )])
}

#[test]
fn progress_in_simple() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    publish(&mut ws, vec![chat("a", 1, None), chat("b", 2, None)]);
    show(&mut ws, "a", 1);
    ws.send("provider:boards", SHELL, snapshot(0));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let compact = "shell/agent-chat#talk-1/progress-board#compact-plan";
    let view = format!("{:?}", ws.slot(compact).unwrap().view());
    assert!(
        view.contains("Job 3") && view.contains("No word for 34 min"),
        "{view}"
    );
    let card = Data::map([
        ("id", "qa".into()),
        ("board", "plan".into()),
        ("job", "j1".into()),
        ("question", "Keep both?".into()),
        ("title", "Job 1".into()),
        ("choices", Data::List(vec!["Yes".into(), "No".into()])),
    ]);
    ws.send(
        "provider:boards",
        SHELL,
        Data::map([("progress_questions", Data::List(vec![card]))]),
    );
    assert!(words(&ws).is_empty());
    show(&mut ws, "b", 2);
    assert!(
        words(&ws).contains("Keep both?"),
        "{} {:?}",
        words(&ws),
        ws.problems()
    );
    publish(&mut ws, vec![
        chat("a", 1, Some("Travel?")),
        chat("b", 2, None),
        chat("c", 3, Some("Another?")),
    ]);
    for text in ["Travel?", "Another?"] {
        let bar = words(&ws);
        for expected in [
            text,
            "Keep both?",
            "Helper question",
            "grants no permissions",
        ] {
            assert!(bar.contains(expected), "{bar}");
        }
        ws.send(
            SHELL,
            "shell/agent-chat#talk-2/asks-bar#asks-2",
            "next".into(),
        );
    }
    press(&mut ws, 2, "Yes");
    assert!(ws.take_outbox().into_iter().any(|(_, _, m)| {
        m.get("progress")
            .and_then(|p| p.get("answer"))
            .and_then(|a| a.get("id"))
            == Some(&Data::from("qa"))
    }));
    ws.send(SHELL, SHELL, "home".into());
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(
        format!("{:?}", ws.slot("shell/simple-home#home").unwrap().view()).contains("Keep both?")
    );
}

#[test]
#[ignore = "timing"]
fn progress_four_helper_cost() {
    let user = tempfile::tempdir().unwrap();
    let mut ws = simple(user.path());
    publish(&mut ws, vec![chat("a", 1, None)]);
    show(&mut ws, "a", 1);
    ws.send("provider:boards", SHELL, snapshot(0));
    for target in [SHELL, "shell/agent-chat#talk-1/progress-board#compact-plan"] {
        let mut times = Vec::new();
        for n in 0..24 {
            let msg = snapshot(n);
            let start = std::time::Instant::now();
            ws.send("provider:boards", target, msg);
            times.push(start.elapsed().as_micros());
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
            if n % 4 == 3 {
                std::thread::sleep(std::time::Duration::from_secs(1))
            }
        }
        times.sort_unstable();
        eprintln!("progress {target}: {times:?} us");
    }
}
