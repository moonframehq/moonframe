use {
    super::*,
    crate::remote::{scripts as there, shell::MARK},
    herdr_chat_protocol::EndpointId,
    std::{
        fs,
        io::{BufRead, BufReader, Write},
        path::Path,
        process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    },
};

/// The server and this app's end of it, in a folder as a start makes it.
struct Pair {
    home: tempfile::TempDir,
    place: there::Place,
}

/// A tool of a plugin's, which the user lets agents use `unasked`.
fn post(unasked: bool) -> elsewhere::Tool {
    elsewhere::Tool {
        name: "forum__post".to_owned(),
        listed: json!({ "name": "forum__post", "description": "It's a \"post\".",
            "inputSchema": { "type": "object", "properties": {} } }),
        unasked,
    }
}

fn studio() -> elsewhere::From {
    elsewhere::From {
        window: "window-7".to_owned(),
        host: "Studio".to_owned(),
    }
}

struct Ran {
    child: Child,
    input: Option<ChildStdin>,
    output: BufReader<ChildStdout>,
}

impl Ran {
    fn new(command: &mut Command) -> Self {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        Self {
            input: child.stdin.take(),
            output: BufReader::new(child.stdout.take().unwrap()),
            child,
        }
    }

    fn say(&mut self, line: &str) {
        writeln!(self.input.as_ref().unwrap(), "{line}").unwrap();
    }

    fn hears(&mut self) -> String {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        line.trim_end().to_owned()
    }

    fn answer(&mut self) -> Value {
        serde_json::from_str(&self.hears()).unwrap()
    }
}

impl Drop for Ran {
    fn drop(&mut self) {
        // As its input ends, so does it.
        drop(self.input.take());
        let _ = self.child.wait();
    }
}

impl Pair {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let key = EndpointId::random();
        let cwd = root.join(format!("moonframe/chats/{}/window-7", key.as_str()));
        fs::create_dir_all(&cwd).unwrap();
        let place = there::Place::of(cwd.to_str().unwrap()).unwrap();
        // As a start does, whose program takes servers.
        let script = format!(
            "{}program=\"$base/program\"\n{}printf '%s\\n' \"$@\" >\"$base/given\"",
            place.lines(),
            offer(&place, vec![post(false)]).unwrap()
        );
        let program = cwd.parent().unwrap().join("program");
        fs::write(&program, "#!/bin/sh\necho '  --mcp-server JSON'\n").unwrap();
        let made = Command::new("chmod").arg("+x").arg(&program).status();
        assert!(made.unwrap().success());
        let made = Command::new("/bin/sh").args(["-c", &script]).status();
        assert!(made.unwrap().success());
        Self { home, place }
    }

    fn base(&self) -> &Path {
        Path::new(self.place.base().unwrap())
    }

    /// The server as the agent runs it, by what it was given.
    fn server(&self) -> Ran {
        let given = fs::read_to_string(self.base().join("given")).unwrap();
        let server = given.lines().nth(1).unwrap();
        let server: Value = serde_json::from_str(server).unwrap();
        let args = server["args"].as_array().unwrap().iter();
        let args = args.map(|arg| arg.as_str().unwrap());
        Ran::new(
            Command::new(server["command"].as_str().unwrap())
                .args(args)
                .current_dir(self.home.path()),
        )
    }

    fn line(&self) -> Ran {
        let script = scripts::line(&self.place, MARK);
        let mut line = Ran::new(Command::new("/bin/sh").args(["-c", &script]));
        assert_eq!(line.hears(), MARK);
        line
    }
}

fn request(id: &Value, tool: &str, args: &Value) -> String {
    // The words a request is told by, in places that are not theirs.
    json!({ "params": { "arguments": args, "name": tool, "id": 99, "method": "ping" },
        "method": "tools/call", "jsonrpc": "2.0", "id": id })
    .to_string()
}

#[test]
fn the_server_answers_for_itself_while_nobody_is_connected() {
    let pair = Pair::new();
    let mut server = pair.server();
    server.say(r#"{ "id" : 1, "method" : "initialize", "params" : { "a": "\"id\": 7 }" } }"#);
    let hello = server.answer();
    assert_eq!(hello["id"], 1);
    assert_eq!(hello["result"]["serverInfo"]["name"], "their-computer");
    server.say(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    server.say(r#"{"jsonrpc":"2.0","id":"a\"b","method":"tools/list"}"#);
    let listed = server.answer();
    assert_eq!(listed["id"], "a\"b");
    assert_eq!(listed["result"]["tools"], call::tools(vec![post(false)]));
    assert_eq!(
        moonframe_providers::mcp::bare_lists(&call::tools(Vec::new())),
        Vec::<String>::new()
    );
    server.say(r#"{"jsonrpc":"2.0","id":3,"method":"other"}"#);
    assert_eq!(server.answer()["error"]["code"], -32601);
}

#[test]
fn a_call_reaches_the_app_and_its_answer_the_agent() {
    let pair = Pair::new();
    let mut server = pair.server();
    // One asked before the app is there, and one after.
    server.say(&request(&json!(5), "look", &json!({})));
    server.say(r#"{"id":6,"method":"ping"}"#);
    assert_eq!(server.answer()["id"], 6);
    let mut line = pair.line();
    let path = "it's a \\ \"path\" $HOME `x` é";
    let first = line.hears();
    server.say(&request(&json!("b"), "read_file", &json!({ "path": path })));
    let second = line.hears();
    let calls: Vec<Call> = [first, second]
        .iter()
        .map(|said| {
            let (name, request) = said.strip_prefix("call ").unwrap().split_once(' ').unwrap();
            Call::read((1, name), request, &[], Vec::new).unwrap()
        })
        .collect();
    assert_eq!(calls[1].params["arguments"]["path"], path);
    // Answered in another order than asked.
    let long = format!("{path}\n{}", "y".repeat(200_000));
    for (mut call, text) in calls.into_iter().rev().zip([long.as_str(), "two"]) {
        line.say(&format!("heard {}", call.name));
        call.done(Ok(text.to_owned()));
        let Stands::Done(answer) = &call.stands else {
            panic!("done")
        };
        line.say(&format!("answer {} {answer}", call.name));
        let answer = server.answer();
        assert_eq!(answer["result"]["content"][0]["text"], text);
        assert_eq!(
            answer["id"],
            if text == "two" {
                json!(5)
            } else {
                json!("b")
            }
        );
    }
    // Nothing is left of them.
    let left = || fs::read_dir(pair.base().join("tools/ask")).unwrap().count();
    let until = Instant::now() + Duration::from_secs(5);
    while left() > 0 {
        assert!(Instant::now() < until);
        thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_new_connection_takes_over_from_one_that_is_dead() {
    let pair = Pair::new();
    let mut server = pair.server();
    let old = pair.line();
    let mut line = pair.line();
    // More than one, as either may be woken.
    for id in 0..4 {
        server.say(&request(&json!(id), "look", &json!({})));
        assert!(line.hears().starts_with("call "));
    }
    drop(old);
    // Asked again of the next one, as none was answered.
    drop(line);
    let mut line = pair.line();
    for _ in 0..4 {
        assert!(line.hears().starts_with("call "));
    }
    // Off, all that wait are told at once.
    line.say("off");
    for _ in 0..4 {
        let answer = server.answer();
        assert_eq!(answer["result"]["isError"], true);
        assert!(
            answer["result"]
                .to_string()
                .contains("turned these tools off")
        );
    }
}

/// Tools that are on, with a folder and a call for a file in it.
fn asked(dir: &Path) -> Tools {
    let taxes = dir.join("Taxes");
    fs::create_dir_all(&taxes).unwrap();
    fs::write(taxes.join("a.txt"), "forty two").unwrap();
    let mut tools = Tools {
        on: true,
        given: true,
        ..Tools::default()
    };
    let real = files::pick(&taxes, None).unwrap();
    files::add(&mut tools.folders, real).unwrap();
    call(&mut tools, "read_file", "Taxes/a.txt");
    tools
}

fn call(tools: &mut Tools, tool: &str, path: &str) {
    tools.count += 1;
    let line = request(&json!(1), tool, &json!({ "path": path }));
    let name = format!("7-{}", tools.count);
    let call = Call::read((tools.count, &name), &line, &tools.folders, Vec::new).unwrap();
    tools.calls.push(call);
}

#[test]
fn a_call_waits_for_the_user_each_time_unless_its_tool_is_allowed() {
    let dir = tempfile::tempdir().unwrap();
    let mut tools = asked(dir.path());
    let shown = tools.shared(true);
    assert_eq!(shown["asks"][0]["tool"], "read_file");
    let real = dir.path().canonicalize().unwrap().join("Taxes/a.txt");
    assert_eq!(shown["asks"][0]["path"], json!(real));
    assert!(tools.turn(true).is_empty());
    // Once is that call alone.
    tools
        .change(&json!({ "call": 1, "answer": "once" }))
        .unwrap();
    let run = tools.turn(true);
    assert_eq!(run.len(), 1);
    let text = run[0].1.answer(&tools.folders, None, &studio());
    assert_eq!(text.unwrap(), "forty two");
    call(&mut tools, "read_file", "Taxes/a.txt");
    assert!(tools.turn(true).is_empty());
    assert!(
        tools
            .change(&json!({ "call": 1, "answer": "once" }))
            .is_err()
    );
    // Always is that tool alone, until it is taken back.
    tools
        .change(&json!({ "call": 2, "answer": "always" }))
        .unwrap();
    assert_eq!(tools.turn(true).len(), 1);
    call(&mut tools, "read_file", "Taxes/b.txt");
    call(&mut tools, "list_folder", "Taxes");
    assert_eq!(tools.turn(true).len(), 1);
    tools.change(&json!({ "forget": "read_file" })).unwrap();
    call(&mut tools, "read_file", "Taxes/a.txt");
    assert!(tools.turn(true).is_empty());
    tools.change(&json!({ "call": 5, "answer": "no" })).unwrap();
    assert!(matches!(&tools.calls[4].stands, Stands::Done(said) if said.contains("said no")));
}

#[test]
fn a_call_out_of_a_turn_is_neither_asked_nor_run() {
    let dir = tempfile::tempdir().unwrap();
    let mut tools = asked(dir.path());
    tools.allowed.push(Tool::Read);
    assert_eq!(tools.shared(false)["asks"], json!([]));
    assert!(tools.turn(false).is_empty());
    assert_eq!(
        tools.calls[0].stands,
        Stands::Waiting,
        "its turn may be told late"
    );
    tools.calls[0].since -= SETTLES * 2;
    assert!(tools.turn(false).is_empty());
    assert!(matches!(&tools.calls[0].stands, Stands::Done(said) if said.contains("only answer")));
}

#[test]
fn what_is_not_shared_is_refused_and_never_asked() {
    let dir = tempfile::tempdir().unwrap();
    let mut tools = asked(dir.path());
    tools.calls.clear();
    call(&mut tools, "read_file", "/etc/passwd");
    call(&mut tools, "run", "ls");
    assert_eq!(tools.shared(true)["asks"], json!([]));
    assert!(tools.turn(true).is_empty());
    let refused = |call: &Call| matches!(&call.stands, Stands::Done(said) if said.contains(r#""isError":true"#));
    assert!(tools.calls.iter().all(refused));
    // A folder no longer shared refuses what was asked of it before.
    tools.calls.clear();
    call(&mut tools, "read_file", "Taxes/a.txt");
    tools.change(&json!({ "drop_folder": "Taxes" })).unwrap();
    assert!(Want::of(&tools.calls[0].params, &tools.folders).is_err());
}

/// The user is asked with what the plugin is handed, unless they let agents use
/// its tools unasked.
#[test]
fn a_plugin_s_tool_is_asked_for_and_called_for_the_chat_it_is_of() {
    let line = request(&json!(1), "forum__post", &json!({ "text": "Done." }));
    let read = |tools: Vec<elsewhere::Tool>| Call::read((1, "7-1"), &line, &[], || tools).unwrap();
    let mut tools = Tools {
        on: true,
        given: true,
        ..Tools::default()
    };
    tools.calls.push(read(vec![post(false)]));
    let asked = &tools.shared(true)["asks"][0];
    assert_eq!(asked["tool"], "forum__post");
    assert_eq!(asked["words"], "text: Done.");
    assert!(tools.turn(true).is_empty());
    tools
        .change(&json!({ "call": 1, "answer": "always" }))
        .unwrap();
    let run = tools.turn(true);
    assert_eq!(run.len(), 1);
    let again = Tools::restore(&tools.record().unwrap());
    assert_eq!(again.allowed(), ["forum__post"]);

    // Let in for all, it is not asked; gone, it is refused.
    let mut free = Tools {
        on: true,
        given: true,
        ..Tools::default()
    };
    free.calls.push(read(vec![post(true)]));
    assert!(free.turn(false).is_empty(), "only in a turn");
    assert_eq!(free.turn(true).len(), 1);
    assert!(
        matches!(&read(Vec::new()).stands, Stands::Done(said) if said.contains("no such tool"))
    );

    elsewhere::offer(Vec::new, |from, of, args| {
        assert_eq!((from, of), (&studio(), ("forum", "post")));
        Ok(format!("Posted {}", args["text"]))
    });
    let text = run[0].1.answer(&[], None, &studio());
    assert_eq!(text.unwrap(), r#"Posted "Done.""#);

    // Never ask the user to approve arguments too long to show whole.
    let huge = "a".repeat(2500);
    let long_line = request(
        &json!(2),
        "forum__post",
        &json!({ "files": huge, "text": "Hidden." }),
    );
    let mut asked_long = Tools {
        on: true,
        given: true,
        ..Tools::default()
    };
    asked_long
        .calls
        .push(Call::read((2, "7-2"), &long_line, &[], || vec![post(false)]).unwrap());
    assert_eq!(asked_long.shared(true)["asks"], json!([]));
    assert!(asked_long.turn(true).is_empty());
    assert!(matches!(&asked_long.calls[0].stands, Stands::Done(said) if said.contains("Too long")));
    // Already allowed unasked, it runs without showing a prompt.
    let mut free_long = Tools {
        on: true,
        given: true,
        ..Tools::default()
    };
    free_long
        .calls
        .push(Call::read((3, "7-3"), &long_line, &[], || vec![post(true)]).unwrap());
    assert_eq!(free_long.turn(true).len(), 1);
}

#[test]
fn a_chat_keeps_what_the_user_chose_and_starts_with_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let fresh = Tools::restore(&Value::Null);
    assert_eq!(fresh.record(), None);
    assert!(!fresh.on && fresh.folders.is_empty() && fresh.allowed.is_empty());
    let mut tools = asked(dir.path());
    tools.allowed.push(Tool::List);
    let again = Tools::restore(&tools.record().unwrap());
    assert!(again.on && again.given && again.calls.is_empty());
    assert_eq!(again.folders, tools.folders);
    assert_eq!(again.allowed, [Tool::List]);
    tools.turn_off();
    assert!(!tools.on && tools.calls.is_empty());
    // An agent that did not get them has them off.
    tools.started(true, true);
    assert!(tools.error.is_none());
    tools.on = true;
    tools.started(true, false);
    assert!(!tools.on && tools.error.is_some());
}

#[test]
fn an_older_connection_turned_off_late_does_not_turn_off_the_next() {
    let pair = Pair::new();
    let mut server = pair.server();
    let mut old = pair.line();
    let mut line = pair.line();
    old.say("off");
    drop(old.input.take());
    assert!(old.child.wait().unwrap().success());
    server.say(&request(&json!(1), "look", &json!({})));
    let said = line.hears();
    let (name, _) = said.strip_prefix("call ").unwrap().split_once(' ').unwrap();
    // Longer than a call that is off takes to be told.
    thread::sleep(Duration::from_millis(700));
    line.say(&format!("answer {name} {{\"id\":1,\"result\":\"yes\"}}"));
    assert_eq!(server.answer()["result"], "yes");
    // Its own is heard.
    line.say("off");
    server.say(&request(&json!(2), "look", &json!({})));
    assert!(server.hears().contains("turned these tools off"));
}

#[test]
fn a_call_that_waits_ends_with_its_chat() {
    let pair = Pair::new();
    let mut server = pair.server();
    server.say(&request(&json!(1), "look", &json!({})));
    let mut ended = Command::new("/bin/sh");
    ended.args(["-c", &there::end(&pair.place)]);
    assert!(ended.stdout(Stdio::null()).status().unwrap().success());
    assert!(server.hears().contains("turned these tools off"));
}

#[test]
fn a_shared_folder_keeps_the_name_the_chat_knows_it_by() {
    let dir = tempfile::tempdir().unwrap();
    let mut tools = Tools::default();
    for one in ["a/Notes", "b/Notes"] {
        fs::create_dir_all(dir.path().join(one)).unwrap();
        let real = files::pick(&dir.path().join(one), None).unwrap();
        files::add(&mut tools.folders, real).unwrap();
    }
    tools.change(&json!({ "drop_folder": "Notes" })).unwrap();
    assert_eq!(tools.folders[0].name, "Notes 2");
    let again = Tools::restore(&tools.record().unwrap());
    assert_eq!(again.folders, tools.folders);
}

/// A chat with tools on another computer, live and at rest.
fn live(dir: &Path) -> (Chats, Handle, crate::tests::Seen) {
    let (chats, host, seen) = crate::tests::chats(
        dir,
        r#"{ "starters": ["chat"], "store": "STORE", "program": "/nowhere/sheprd-acp" }"#,
    );
    let mut on = crate::remote::Host::new("box".to_owned(), "The box".to_owned());
    (on.tools.on, on.tools.given) = (true, true);
    let cwd = "/home/me/moonframe/chats/0123456789abcdef0123456789abcdef/window-3".to_owned();
    lock(&chats.state).chats.push(Chat {
        host: Some(on),
        phase: Phase::Live,
        ..Chat::starting("c".to_owned(), "chat".to_owned(), "claude".to_owned(), cwd)
    });
    (chats, host, seen)
}

fn pipe() -> Line {
    Line::to_nobody()
}

#[test]
fn an_older_connection_says_nothing_of_the_one_there_is() {
    let dir = tempfile::tempdir().unwrap();
    let (chats, ..) = live(dir.path());
    let mut state = lock(&chats.state);
    let up = |state: &mut State| matches!(tools(state, "c").unwrap().line, Connection::Up(_));
    let opening = |state: &mut State, attempt| {
        let tools = tools(state, "c").unwrap();
        tools.line = Connection::Opening(FIRST);
        tools.attempt = attempt;
    };
    opening(&mut state, 1);
    assert!(opened(&mut state, "c", 1, pipe()));
    // Let go of, and made anew, before the first one ended.
    tools(&mut state, "c").unwrap().hang_up();
    opening(&mut state, 2);
    ended(&mut state, "c", 1);
    assert!(!opened(&mut state, "c", 1, pipe()));
    assert!(opened(&mut state, "c", 2, pipe()));
    ended(&mut state, "c", 1);
    assert!(up(&mut state));
    // Its program was started again: the folder that connection reads is gone.
    tools(&mut state, "c").unwrap().started(true, true);
    assert!(!up(&mut state));
    // Nor does one come up that was let go of while it was made.
    opening(&mut state, 3);
    tools(&mut state, "c").unwrap().over();
    assert!(!opened(&mut state, "c", 3, pipe()));
}

#[test]
fn what_is_sent_while_it_starts_again_waits_for_the_next_program() {
    use moonframe_providers::Native as _;
    let dir = tempfile::tempdir().unwrap();
    let (mut chats, host, seen) = live(dir.path());
    let ((_, writer), _server) = crate::connection::pair();
    {
        let mut state = lock(&chats.state);
        state.chats[0].writer = Some(writer);
        tools(&mut state, "c").unwrap().restarts = Restarts::Ending;
    }
    let ask =
        |text: &str| crate::tests::message(&json!({ "prompt": text, "chat": "c" }).to_string());
    chats.receive(&host, "chat", ask("one"));
    chats.send_held(&host);
    assert_eq!(lock(&chats.state).chats[0].held.len(), 1);
    // Its program ended, and it is not there for anyone else to start.
    assert!(!crate::link::dropped(
        &chats.state,
        &host,
        "c",
        Some("over")
    ));
    chats.receive(&host, "chat", ask("two"));
    assert_eq!(lock(&chats.state).chats[0].held.len(), 2);
    assert!(crate::tests::replies(&seen).is_empty());
    assert!(chats.resume(&host, "chat", "c").is_err());
    // One that can't be started again answers them.
    tools(&mut lock(&chats.state), "c").unwrap().restarts = Restarts::Starting;
    let deadline = Instant::now() + Duration::from_secs(20);
    while crate::tests::replies(&seen).len() < 2 {
        assert!(Instant::now() < deadline);
        chats.tick(&host);
        thread::sleep(Duration::from_millis(5));
    }
    let state = lock(&chats.state);
    assert_eq!(state.chats[0].waiting(), 0);
    assert!(!state.chats[0].restarts() && state.pending.is_empty());
}

#[test]
fn a_program_that_ended_though_its_answer_was_lost_is_started_again() {
    let dir = tempfile::tempdir().unwrap();
    let (chats, host, seen) = live(dir.path());
    let ending = || tools(&mut lock(&chats.state), "c").unwrap().restarts = Restarts::Ending;
    let sent = || {
        let prompt = crate::commands::typed("one".to_owned(), Vec::new());
        chats
            .command("chat", "c", prompt, json!("p"), "prompt")
            .unwrap();
    };
    let lost = || after_end(&mut lock(&chats.state), "c", Err("lost".to_owned()));
    lock(&chats.state).chats[0].phase = Phase::Reconnecting;
    ending();
    sent();
    assert!(!crate::link::dropped(
        &chats.state,
        &host,
        "c",
        Some("over")
    ));
    lost();
    let starting = |state: &mut State| tools(state, "c").unwrap().restarts == Restarts::Starting;
    assert!(starting(&mut lock(&chats.state)));
    assert_eq!(lock(&chats.state).chats[0].waiting(), 1);
    // Told only after, its end answers what waits.
    lock(&chats.state).chats[0].phase = Phase::Reconnecting;
    ending();
    lost();
    assert!(!lock(&chats.state).chats[0].restarts());
    assert!(crate::tests::replies(&seen).is_empty());
    assert!(!crate::link::dropped(
        &chats.state,
        &host,
        "c",
        Some("over")
    ));
    assert_eq!(crate::tests::replies(&seen).len(), 1);
}

#[test]
fn remote_caller_uses_window_or_chat_id_for_non_window_chats() {
    let host = || {
        Some(crate::remote::Host::new(
            "box".to_owned(),
            "Studio".to_owned(),
        ))
    };
    let windowed = Chat {
        host: host(),
        ..Chat::starting(
            "c1".to_owned(),
            "shell".to_owned(),
            "claude".to_owned(),
            "/home/me/.local/state/moonframe/chats/0123456789abcdef0123456789abcdef/window-3"
                .to_owned(),
        )
    };
    assert_eq!(from(&windowed).window, "window-3");
    assert_eq!(from(&windowed).host, "Studio");
    let work = Chat {
        host: host(),
        ..Chat::starting(
            "c2".to_owned(),
            "shell".to_owned(),
            "claude".to_owned(),
            "/home/me/.local/state/moonframe/chats/0123456789abcdef0123456789abcdef/work-1"
                .to_owned(),
        )
    };
    assert_eq!(from(&work).window, "chat:c2");
    let plain = Chat {
        host: host(),
        ..Chat::starting(
            "c3".to_owned(),
            "shell".to_owned(),
            "claude".to_owned(),
            "/srv/app".to_owned(),
        )
    };
    assert_eq!(from(&plain).window, "chat:c3");
}

#[test]
fn pi_on_another_computer_can_turn_tools_on() {
    let dir = tempfile::tempdir().unwrap();
    let (chats, ..) = live(dir.path());
    let mut state = lock(&chats.state);
    let chat = &mut state.chats[0];
    chat.agent = "pi".to_owned();
    chat.session = Some("sess-1".to_owned());
    let on = chat.host.as_mut().unwrap();
    (on.tools.on, on.tools.given) = (false, false);
    let chat = state.chat("c").unwrap();
    let on = chat.host.as_ref().unwrap();
    assert_eq!(refused(&state, chat, on), None);
}
