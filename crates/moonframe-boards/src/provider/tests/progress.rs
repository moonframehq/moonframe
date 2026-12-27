use {
    crate::{
        mcp,
        provider::tests::{Rig, address, rig},
    },
    moonframe_providers::mcp::pass,
    serde_json::{Value, json},
    std::{
        io::{BufRead, BufReader, Write},
        os::unix::net::UnixStream,
        path::Path,
        sync::Barrier,
        thread,
        time::Duration,
    },
};

fn plan() -> Value {
    let jobs: Vec<_> = (1..=4)
        .map(|n| {
            json!({
                "id":format!("j{n}"), "title":format!("Job {n}"),
                "steps":[{"id":"s","text":"Read"}]
            })
        })
        .collect();
    json!({"title":"Release","jobs":jobs})
}

pub(super) fn simultaneous(rig: &Rig, socket: &Path, key: &str) {
    let ask = |id, tool, args: Value| mcp::ask(socket, ("window-1", key), id, tool, &args);
    assert!(ask(Some("a1"), "progress_open", plan()).is_err());
    let board = ask(Some("own"), "progress_open", plan()).unwrap();
    let barrier = Barrier::new(4);
    thread::scope(|scope| {
        for (n, id) in ["a1", "b1", "c1", "d1"].into_iter().enumerate() {
            let args = json!({"board":board,"job":format!("j{}",n+1),"step":"s","state":"said","add_steps":[{"id":"test","text":"Test"}]});
            let barrier = &barrier;
            scope.spawn(move || {
                barrier.wait();
                ask(Some(id), "progress_report", args).unwrap();
            });
        }
    });
    let read = || ask(None, "board_read", json!({"board":board})).unwrap();
    assert_eq!(read().matches("\"said\"").count(), 4);
    assert_eq!(read().matches("\"Test\"").count(), 4);
    let check = json!({"board":board,"job":"j1","step":"s","state":"checked"});
    for caller in [None, Some("a1"), Some("b1"), Some("late")] {
        assert!(ask(caller, "progress_report", check.clone()).is_err());
    }
    for caller in [None, Some("b1"), Some("late"), Some("own")] {
        assert!(
            ask(
                caller,
                "progress_report",
                json!({"board":board,"job":"j1","line":"overwrite"})
            )
            .is_err()
        );
    }
    ask(Some("own"), "progress_report", check).unwrap();
    let before = read();
    for args in [
        json!({"state":"now","step":"s"}),
        json!({"line":"backdate","at":1}),
        json!({"add_steps":[{"id":"s","text":"duplicate"}]}),
    ] {
        let mut args = args;
        args["board"] = board.clone().into();
        args["job"] = "j1".into();
        assert!(ask(Some("a2"), "progress_report", args).is_err());
    }
    for tool in ["board_change", "board_undo", "board_open"] {
        assert!(ask(Some("own"), tool, json!({"board":board})).is_err());
    }
    assert_eq!(before, read());
    assert!(!before.contains("toolu_started"));
    assert!(
        rig.tool("window-2", "board_read", &json!({"board":board}))
            .is_err()
    );
}

#[test]
fn progress_pass_is_issued_after_number_reuse_and_kept_on_resume() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path(), "warm", false);
    rig.tell("shell", &json!({"progress":{"show":"window-1"}}));
    let launch = |numbered| {
        let answering = rig.boards.answering.as_ref().unwrap();
        let servers = answering
            .servers(Path::new("/app"), "window-1", numbered)
            .unwrap();
        std::fs::read_to_string(servers[0]["args"][7].as_str().unwrap()).unwrap()
    };
    let socket = address(rig.host.dir(), &rig.boards.key);
    let ask =
        |key: &str, tool, args: Value| mcp::ask(&socket, ("window-1", key), None, tool, &args);
    let previous = launch(false);
    let old = ask(&previous, "progress_open", plan()).unwrap();
    ask(&previous, "board_open", json!({"title":"Earlier"})).unwrap();
    rig.sent.lock().unwrap().clear();
    let warm = launch(true);
    rig.heard("shell", |msg| {
        msg["progress_snapshot"]["window"] == "window-1"
            && msg["progress_snapshot"]["board"].is_null()
    });
    assert!(ask(&previous, "progress_open", plan()).is_err());
    assert!(ask(&warm, "board_read", json!({"board":old})).is_err());
    assert!(ask(&warm, "board_read", json!({"board":"earlier"})).is_err());
    let current = ask(&warm, "progress_open", plan()).unwrap();
    ask(&warm, "board_open", json!({"title":"Current"})).unwrap();
    let resumed = launch(false);
    assert_eq!(resumed, warm);
    ask(&resumed, "board_read", json!({"board":current})).unwrap();
    ask(&resumed, "board_read", json!({"board":"current"})).unwrap();
    rig.tell("shell", &json!({"revoke":"window-1"}));
    assert!(ask(&warm, "board_list", json!({})).is_err());
}

#[test]
fn without_its_store_a_pass_still_ends_with_its_chat_and_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let generation = |rig: &Rig| {
        let access = &rig.boards.access;
        access
            .progress
            .generation(&access.chat("window-1"))
            .unwrap()
    };
    let mut first = rig(dir.path(), "lost", false);
    // As when its file could not be opened.
    first.boards.access.progress.close();
    let socket = address(first.host.dir(), &first.boards.key);
    let secret = pass::secret(&first.boards.key).unwrap();
    let old = generation(&first);
    assert!(old < 0);
    assert_eq!(generation(&first), old);
    let list = |generation: i64| {
        let key = pass::pass(&secret, &format!("window-1/{generation}"));
        mcp::ask(&socket, ("window-1", &key), None, "board_list", &json!({}))
    };
    list(old).unwrap();
    first.tell("shell", &json!({"revoke":"window-1"}));
    assert!(list(old).is_err());
    let new = generation(&first);
    assert_ne!(new, old);
    list(new).unwrap();
    // The same for every run was the old one.
    assert!(list(-1).is_err());
    drop(first);
    let next = rig(dir.path(), "lost", false);
    next.boards.access.progress.close();
    assert!(![old, new].contains(&generation(&next)));
}

#[test]
fn progress_survives_reopen_and_disappears_on_revoke() {
    let dir = tempfile::tempdir().unwrap();
    let first = rig(dir.path(), "save", false);
    let board = first.tool("window-1", "progress_open", &plan()).unwrap();
    let author =
        crate::author::Author::of(first.boards.access.chat("window-1"), 0, "window-1", None);
    let report = json!({"board":board,"job":"j2","question":"Continue?","choices":["Yes","No"]});
    assert!(
        first
            .boards
            .access
            .progress
            .call(
                &author,
                "progress_report",
                &report,
                Some("expire".into()),
                Duration::from_millis(5)
            )
            .unwrap_err()
            .contains("No answer")
    );
    let args = json!({"board":board,"job":"j2","step":"s","state":"said"});
    first.tool("window-1", "progress_report", &args).unwrap();
    drop(first);
    let mut next = rig(dir.path(), "save", false);
    assert!(
        next.tool("window-1", "board_read", &json!({"board":board}))
            .unwrap()
            .contains("said")
    );
    let socket = address(next.host.dir(), &next.boards.key);
    let old = pass::pass(&pass::secret(&next.boards.key).unwrap(), "window-1");
    let stale = crate::author::Author::of(next.boards.access.chat("window-1"), 0, "window-1", None);
    next.tell("shell", &json!({"revoke":"window-1"}));
    let delayed = || {
        next.boards
            .access
            .progress
            .run(&stale, "progress_open", &plan(), None)
    };
    assert!(delayed().unwrap_err().contains("ended"));
    assert!(mcp::ask(&socket, ("window-1", &old), None, "progress_open", &plan()).is_err());
    let new = next.tool("window-1", "progress_open", &plan()).unwrap();
    assert!(delayed().is_err());
    next.tool("window-1", "board_read", &json!({"board":new}))
        .unwrap();
    assert!(next.tool("window-1", "progress_report", &args).is_err());
}

#[test]
fn progress_questions_do_not_hold_stdio_and_only_shell_answers() {
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path(), "questions", false);
    rig.tell("shell", &json!({"progress":{"show":"window-1"}}));
    let board = rig.tool("window-1", "progress_open", &plan()).unwrap();
    let path = address(rig.host.dir(), &rig.boards.key);
    let key = pass::pass(&pass::secret(&rig.boards.key).unwrap(), "window-1");
    let (server, mut client) = UnixStream::pair().unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let handle = thread::spawn(move || {
        mcp::serve(
            &path,
            "window-1",
            &key,
            BufReader::new(server.try_clone().unwrap()),
            server,
        )
        .unwrap()
    });
    let mut reader = BufReader::new(client.try_clone().unwrap());
    let mut receive = || {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    let call = |id: u32, args: Value| json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":{"name":"progress_report","arguments":args}});
    let question =
        |job: &str| json!({"board":board,"job":job,"question":"Keep both?","choices":["Yes","No"]});
    writeln!(client, "{}", call(1, question("j1"))).unwrap();
    let first = rig.heard("shell", |msg| msg["progress_questions"][0]["job"] == "j1");
    let id = &first["progress_questions"][0]["id"];
    let answer = |choice: &str| json!({"progress":{"answer":{"id":id,"choice":choice}}});
    rig.tell("window-1", &answer("No"));
    rig.tell("shell", &answer("forged"));
    writeln!(
        client,
        "{}",
        call(2, json!({"board":board,"job":"j2","line":"still moving"}))
    )
    .unwrap();
    let second = receive();
    assert_eq!(second["id"], 2);
    assert_eq!(second["result"]["isError"], false);
    writeln!(client, "{}", call(5, question("j4"))).unwrap();
    let both = rig.heard("shell", |msg| msg["progress_questions"][1]["job"] == "j4");
    let other = &both["progress_questions"][1]["id"];
    rig.tell(
        "shell",
        &json!({"progress":{"answer":{"id":other,"choice":"No"}}}),
    );
    let result = receive();
    assert_eq!(result["id"], 5);
    assert!(
        result
            .to_string()
            .contains("Helper reply (no permission granted): No")
    );
    rig.tell("shell/progress-question#card", &answer("Yes"));
    let result = receive();
    assert_eq!(result["id"], 1);
    assert!(
        result
            .to_string()
            .contains("Helper reply (no permission granted): Yes")
    );
    writeln!(client, "{}", call(3, question("j3"))).unwrap();
    rig.heard("shell", |msg| msg["progress_questions"][0]["job"] == "j3");
    writeln!(
        client,
        "{}",
        json!({"method":"notifications/cancelled","params":{"requestId":3}})
    )
    .unwrap();
    // Reuse the cancelled id immediately, before sending any other request.
    writeln!(client, "{}", call(3, question("j2"))).unwrap();
    let replacement = rig.heard("shell", |msg| msg["progress_questions"][0]["job"] == "j2");
    let replacement_id = &replacement["progress_questions"][0]["id"];
    writeln!(
        client,
        "{}",
        call(4, json!({"board":board,"job":"j3","line":"cancelled"}))
    )
    .unwrap();
    let result = receive();
    assert_eq!(result["id"], 4);
    assert_eq!(result["result"]["isError"], false);
    rig.tell(
        "shell",
        &json!({"progress":{"answer":{"id":replacement_id,"choice":"Yes"}}}),
    );
    let result = receive();
    assert_eq!(result["id"], 3);
    assert!(
        result
            .to_string()
            .contains("Helper reply (no permission granted): Yes")
    );
    rig.sent.lock().unwrap().clear();
    writeln!(client, "{}", call(6, question("j2"))).unwrap();
    rig.heard("shell", |msg| msg["progress_questions"][0]["job"] == "j2");
    client.shutdown(std::net::Shutdown::Write).unwrap();
    handle.join().unwrap();
    rig.tool(
        "window-1",
        "progress_report",
        &json!({"board":board,"job":"j2","line":"resumed"}),
    )
    .unwrap();
}

#[test]
fn progress_updates_only_the_live_simple_component() {
    use {
        moonframe_core::{AppLayer, Roots, SHELL, Workspace},
        moonframe_providers::{from_json, to_json},
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = tempfile::tempdir().unwrap();
    let mut rig = rig(dir.path(), "live", false);
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: vec![],
    };
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(app),
        None,
        dir.path().join("user"),
    );
    let mut ws = Workspace::open(roots, false);
    let service = json!({"available":true,"default":"claude","cwd":"/mods","chats":[{
        "owner":"shell","id":"work","cwd":"/mods/window-1","status":"live",
        "view":{"status":"idle","permissions":[],"title":"Work","subagents":[
            {"call_id":"task","label":"Read","status":"stopped"},
            {"call_id":"background","label":"Build","status":"unknown"}
        ]}
    }]});
    ws.set_host("chat", from_json(&service).unwrap());
    ws.send(
        SHELL,
        SHELL,
        from_json(&json!({"open":{"chat":"work","window":1}})).unwrap(),
    );
    let relay = |ws: &mut Workspace, rig: &mut Rig| {
        for (provider, from, msg) in ws.take_outbox() {
            if provider == "boards" {
                rig.tell(&from, &to_json(&msg))
            }
        }
        let messages = std::mem::take(&mut *rig.sent.lock().unwrap());
        for (to, msg) in messages {
            ws.send("provider:boards", &to, from_json(&msg).unwrap());
        }
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    };
    relay(&mut ws, &mut rig);
    let board = rig.tool("window-1", "progress_open", &plan()).unwrap();
    relay(&mut ws, &mut rig);
    let component = board.replace(':', "-");
    let id = format!("shell/agent-chat#talk-1/progress-board#compact-{component}");
    assert!(format!("{:?}", ws.slot(&id).unwrap().view()).contains("Job 4"));
    relay(&mut ws, &mut rig);
    let access = &rig.boards.access;
    for (job, parent) in [("j2", "task"), ("j3", "background")] {
        let mut helper = crate::author::Author::of(access.chat("window-1"), 0, "window-1", None);
        helper.role = Some(moonframe_providers::mcp::caller::Caller::Helper(
            parent.into(),
        ));
        access
            .progress
            .run(
                &helper,
                "progress_report",
                &json!({"board":board,"job":job,"step":"s","state":"now"}),
                None,
            )
            .unwrap();
    }
    relay(&mut ws, &mut rig);
    let text = format!("{:?}", ws.slot(&id).unwrap().view());
    assert!(text.contains("Stopped") && text.contains("Read"), "{text}");
    let report = json!({"board":board,"job":"j1","step":"s","state":"said"});
    rig.tool("window-1", "progress_report", &report).unwrap();
    assert_eq!(rig.sent.lock().unwrap()[0].0, id);
    relay(&mut ws, &mut rig);
    assert!(format!("{:?}", ws.slot(&id).unwrap().view()).contains("Finished"));
    ws.set_window(moonframe_core::WindowState {
        size: Some((1300, 800)),
        active: true,
        ..Default::default()
    });
    ws.send(
        SHELL,
        SHELL,
        from_json(&json!({"subagents":"work","window":1,"job":"j1"})).unwrap(),
    );
    relay(&mut ws, &mut rig);
    let panel = format!("shell/side-panel#side/progress-board#expanded-{component}");
    assert!(format!("{:?}", ws.slot(&panel).unwrap().view()).contains("Reported"));
    assert!(!format!("{:?}", ws.slot(&id).unwrap().view()).contains("Job 4"));
    for x in [0, 1, 0] {
        ws.send(
            SHELL,
            "shell/side-panel#side",
            from_json(&json!({"tab_drop":"subagents","carry":{"panel_tab":"progress"},"x":x}))
                .unwrap(),
        );
        let state = ws
            .slot("shell/side-panel#side")
            .unwrap()
            .state()
            .unwrap()
            .unwrap();
        let tabs = to_json(&state);
        let order = tabs["chats"]["work"]["order"].as_array().unwrap();
        assert_eq!(
            order.iter().filter(|id| *id == "progress").count(),
            1,
            "{order:?}"
        );
        assert_eq!(
            order[0],
            if x == 0 {
                "progress"
            } else {
                "subagents"
            }
        );
    }
    // Answer directly on the expanded card through the provider outbox.
    let access = std::sync::Arc::clone(&rig.boards.access);
    let args = json!({"board":board,"job":"j4","question":"Keep both?","choices":["Keep","Skip"]});
    let waiting = thread::spawn(move || {
        let author = crate::author::Author::of(access.chat("window-1"), 0, "window-1", None);
        access.progress.call(
            &author,
            "progress_report",
            &args,
            Some("card".into()),
            Duration::from_secs(5),
        )
    });
    rig.heard("shell", |msg| msg["progress_questions"][0]["job"] == "j4");
    relay(&mut ws, &mut rig);
    fn choose(node: &moonframe_core::Node) -> Option<moonframe_core::Action> {
        use moonframe_core::Node;
        match node {
            Node::Button(b) if b.label == "Keep" => b.action.clone(),
            Node::Stack(stack) => stack.children.iter().find_map(choose),
            _ => None,
        }
    }
    let button = choose(ws.slot(&panel).unwrap().view().unwrap()).unwrap();
    ws.dispatch(&panel, &button);
    relay(&mut ws, &mut rig);
    assert_eq!(
        waiting.join().unwrap().unwrap(),
        "Helper reply (no permission granted): Keep"
    );
    ws.send(SHELL, SHELL, "home".into());
    relay(&mut ws, &mut rig);
    rig.tool("window-1", "progress_report", &report).unwrap();
    assert!(rig.sent.lock().unwrap().is_empty());
}
