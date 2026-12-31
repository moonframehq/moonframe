use {
    super::*,
    herdr_chat_protocol::{ClientMessage, Command, Entry, EntryId, Transcript, read_frame},
    serde_json::json,
    std::path::Path,
};

fn completed(end: TurnEnd) -> Chat {
    let mut chat = Chat::starting("case".into(), "shell".into(), "codex".into(), String::new());
    chat.phase = Phase::Live;
    chat.validation = Some(Run::default());
    let mut transcript = Transcript::new("Test");
    transcript.status = Status::Idle;
    turn(&mut transcript, "Build a board".into(), end);
    chat.transcript = Some(transcript);
    chat
}

fn turn(t: &mut Transcript, text: String, end: TurnEnd) {
    let summary = serde_json::from_value(json!({ "end": end, "duration_ms": 100 })).unwrap();
    for kind in [
        EntryKind::User {
            text,
            files: 0,
            note: None,
            guest: None,
        },
        EntryKind::Turn(summary),
    ] {
        t.entries.push(Entry {
            id: EntryId(t.entries.len() as u64 + 1),
            kind,
        });
    }
}

fn app() -> Editable {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut layers = vec![("toolbox".into(), root.join("app"))];
    layers.extend(
        crate::tests::simple_packages(&root)
            .into_iter()
            .map(|p| ("package".into(), p)),
    );
    Editable {
        layers,
        app: root.join("apps/simple"),
        ..Editable::default()
    }
}

fn window(source: &str) -> Files {
    Files::from([("main.luau".into(), source.as_bytes().to_vec())])
}

#[test]
fn headless_check_reports_only_the_generated_window() {
    let check = |source| validate(&app(), "window-2", &window(source), Default::default()).unwrap();
    assert_eq!(
        check(r#"return mod {view=function() return ui.text "Okay" end}"#),
        None
    );
    for (source, expected) in [
        (
            r#"return mod {view=function() return ui.button{"Go", variant="secondary"} end}"#,
            "secondary",
        ),
        (
            r#"return mod {view=function() return ui.text{"Hi",width=5} end}"#,
            "width",
        ),
        (
            r#"return mod {view=function() return ui.text(nil-1) end}"#,
            "nil",
        ),
        ("return mod {", "window-2"),
    ] {
        let error = check(source).unwrap();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn generated_windows_see_the_hosts_feature_gated_components() {
    let files = window(
        r#"local conversations = use "conversation-list"
        return mod { view = function() return ui.text "Okay" end }"#,
    );
    let check = |enabled| {
        validate(
            &app(),
            "window-2",
            &files,
            BTreeMap::from([("messaging".into(), enabled)]),
        )
        .unwrap()
    };
    assert_eq!(check(true), None);
    assert!(check(false).unwrap().contains("conversation-list"));
}

#[test]
fn only_the_latest_uninterrupted_creation_can_repair() {
    for end in [
        TurnEnd::Cancelled,
        TurnEnd::Refused,
        TurnEnd::Failed,
        TurnEnd::Limit,
    ] {
        assert!(!finished(&completed(end), 2));
    }
    let mut chat = completed(TurnEnd::Done);
    assert!(finished(&chat, 2));
    assert!(!finished(&chat, 1));
    chat.closing = true;
    assert!(!finished(&chat, 2));
    chat.closing = false;
    let t = chat.transcript.as_mut().unwrap();
    turn(t, "Please wait".into(), TurnEnd::Done);
    assert!(!finished(&chat, 4));
    chat.validation = None;
    assert!(!finished(&chat, 4));
}

#[test]
fn retries_are_bounded_and_each_needs_a_new_error_and_turn() {
    let mut chat = completed(TurnEnd::Done);
    let ((_, writer), (mut server, _)) = crate::connection::pair();
    chat.writer = Some(writer);
    for i in 0..LIMIT {
        let entry = chat
            .transcript
            .as_ref()
            .unwrap()
            .entries
            .last()
            .unwrap()
            .id
            .0;
        assert!(finished(&chat, entry));
        assert!(!asked(&chat));
        respond(&mut chat, Some(format!("test error {i}")));
        assert!(!finished(&chat, entry));
        // Until its agent begins, no other repair of the window does.
        assert!(asked(&chat));
        let sent = chat.validation.as_ref().unwrap().after;
        // Nor is it waited for once it can not begin.
        unsent(&mut chat, Some(CommandId::random()));
        assert!(asked(&chat));
        for gone in [sent.map(|(command, _)| command), None] {
            unsent(&mut chat, gone);
            assert!(!asked(&chat));
            chat.validation.as_mut().unwrap().after = sent;
        }
        let Some(ClientMessage::Command {
            command: Command::Prompt { text, .. },
            ..
        }) = read_frame(&mut server).unwrap()
        else {
            panic!()
        };
        let (context, visible) = moonframe_chat_view::unframe(&text);
        assert!(context.unwrap().contains(&format!("test error {i}")));
        assert!(visible.contains("Automatic window repair"));
        turn(chat.transcript.as_mut().unwrap(), text, TurnEnd::Done);
    }
    respond(&mut chat, Some("another error".into()));
    assert_eq!(chat.validation.unwrap().sent, LIMIT);
}

#[test]
fn successful_or_repeated_checks_stop() {
    for result in [None, Some("same".to_owned())] {
        let mut chat = completed(TurnEnd::Done);
        let ((_, writer), _peer) = crate::connection::pair();
        chat.writer = Some(writer);
        chat.validation = Some(Run {
            sent: 1,
            checks: vec![Some("same".into())],
            after: None,
        });
        respond(&mut chat, result);
        assert!(!asked(&chat));
        assert_eq!(chat.validation.unwrap().sent, 1);
    }
}

/// Run against the original saved outputs, independently of the scoring
/// probe, without invoking an agent. Also exercises the superfluous-repair
/// case where a native component has no accessible nodes without its provider.
#[test]
#[ignore = "requires SIMPLE_REPLAY from a previous Prompt to App run"]
fn validate_saved_windows() {
    let root = std::env::var_os("SIMPLE_REPLAY").unwrap();
    let mut elapsed = Vec::new();
    let mut rejected = Vec::new();
    for case in fs::read_dir(Path::new(&root).join("cases")).unwrap() {
        let case = case.unwrap().path();
        let probe = case.join("evaluation.json");
        if !probe.is_file() {
            continue;
        }
        let evaluation: serde_json::Value =
            serde_json::from_slice(&fs::read(probe).unwrap()).unwrap();
        let source = files::read(&case.join("user/mods/window-1"))
            .unwrap()
            .unwrap();
        let began = std::time::Instant::now();
        let error = validate(&app(), "window-1", &source, Default::default()).unwrap();
        elapsed.push(began.elapsed());
        if error.is_some() {
            rejected.push(case.file_name().unwrap().to_string_lossy().into_owned());
        }
        let failure = evaluation["error"]
            .as_str()
            .is_some_and(|why| why != "no accessible nodes");
        assert_eq!(error.is_some(), failure, "{} {error:?}", case.display());
    }
    elapsed.sort_unstable();
    eprintln!(
        "{} windows, validation median {:?}, rejected {rejected:?}",
        elapsed.len(),
        elapsed[elapsed.len() / 2]
    );
}
