//! Edge cases for Simple's app chat panel (`app-chat`, `app-chat-agents`,
//! `chat-context`, `agent-chat`, `simple-chat`): first-turn pin merging,
//! waiting-prompt pin isolation, late start replies, remote persona briefs,
//! and UTF-8 session title truncation.
use {
    super::{
        simple_app_go::{ask_panel, key, names, panel, service, show, studio_app, two_apps},
        *,
    },
    crate::SHELL,
};

#[test]
fn first_pin_keeps_persona_and_starting_instructions() {
    let (_dir, mut ws) = studio_app();
    show(&mut ws, "window-10");
    let k1 = key(&ws);
    let pin = Data::map([
        ("id", "beat-1".into()),
        ("label", "B01 - Opening".into()),
        ("text", "Frame 102 at 0:04:06".into()),
    ]);
    ask_panel(&mut ws, "window-10", 1.0, &k1, vec![
        ("show", "side".into()),
        ("pin", pin),
    ]);

    let talk = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-director-1";
    let _ = ws.take_outbox();
    ws.send(
        talk,
        talk,
        Data::map([("msg", "send".into()), ("value", "Check pacing".into())]),
    );
    let outbox = ws.take_outbox();
    let start_msg = outbox
        .iter()
        .find(|(_, _, msg)| msg.get("start").is_some())
        .expect("start sent");
    let ctx = start_msg
        .2
        .get("context")
        .and_then(Data::as_str)
        .expect("start context present");
    assert!(ctx.contains("You are acting as Director."), "{ctx}");
    assert!(
        ctx.contains("Focus on pacing, framing, and story beats."),
        "{ctx}"
    );
    assert!(ctx.contains("B01 - Opening"), "{ctx}");
    assert!(ctx.contains("Frame 102 at 0:04:06"), "{ctx}");

    ws.send(
        "provider:chat",
        talk,
        Data::map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", "d-pin".into()),
            ("cwd", "/mods/window-24".into()),
        ]),
    );
    let sent = ws.take_outbox();
    let prompt = sent
        .iter()
        .find(|(_, _, msg)| msg.get("prompt") == Some(&"Check pacing".into()))
        .expect("first prompt sent");
    assert!(
        prompt.2.get("context").is_none(),
        "first prompt keeps start.context intact: {:?}",
        prompt.2.get("context")
    );
}

#[test]
fn waiting_prompt_without_pin_does_not_gain_a_later_pin() {
    let (_dir, mut ws) = two_apps();
    show(&mut ws, "in-activity");
    ws.send(SHELL, "app-chat#app-chat", "side".into());

    let talk = "shell/app-chat#app-chat/agent-chat#talk-app-in-activity";
    let _ = ws.take_outbox();
    ws.send(
        talk,
        talk,
        Data::map([("msg", "send".into()), ("value", "General question".into())]),
    );
    let start_out = ws.take_outbox();
    let start_ctx = start_out
        .iter()
        .find(|(_, _, msg)| msg.get("start").is_some())
        .and_then(|(_, _, msg)| msg.get("context"))
        .and_then(Data::as_str)
        .unwrap_or("");
    assert!(!start_ctx.contains("Late Beat"), "{start_ctx}");

    // While the agent is booting up, the app publishes a pin.
    let k1 = key(&ws);
    ask_panel(&mut ws, "in-activity", 1.0, &k1, vec![(
        "pin",
        Data::map([
            ("id", "late".into()),
            ("label", "Late Beat".into()),
            ("text", "Added after send".into()),
        ]),
    )]);
    ws.send(
        "provider:chat",
        talk,
        Data::map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", "c-late".into()),
            ("cwd", "/mods/window-25".into()),
        ]),
    );
    let sent = ws.take_outbox();
    let prompt = sent
        .iter()
        .find(|(_, _, msg)| msg.get("prompt") == Some(&"General question".into()))
        .expect("waiting prompt sent");
    let ctx = prompt.2.get("context").and_then(Data::as_str).unwrap_or("");
    assert!(
        !ctx.contains("Late Beat") && !ctx.contains("Added after send"),
        "later pin must not attach to an already-queued prompt: {ctx}"
    );
}

#[test]
fn late_start_reply_does_not_hijack_newer_or_picked_session() {
    let (_dir, mut ws) = studio_app();
    show(&mut ws, "window-10");
    ws.send(SHELL, "app-chat#app-chat", "side".into());

    // Start Director seat 1, then immediately click `+` to open fresh seat 2
    // before seat 1's start reply arrives.
    let talk1 = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-director-1";
    ws.send(
        talk1,
        talk1,
        Data::map([("msg", "send".into()), ("value", "First take".into())]),
    );
    ws.send(SHELL, "app-chat#app-chat", "new-session".into());
    ws.send(
        "provider:chat",
        talk1,
        Data::map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", "d-slow".into()),
            ("cwd", "/mods/window-26".into()),
        ]),
    );

    let bucket = panel(&ws)
        .get("sessions")
        .and_then(|s| s.get("window-10/director"))
        .cloned()
        .expect("director bucket");
    assert!(
        bucket.get("active").is_none(),
        "late reply from older seat must not replace the new empty seat: {bucket:?}"
    );
    let Some(Data::List(list)) = bucket.get("list") else {
        panic!("session list missing: {bucket:?}");
    };
    assert!(
        list.iter()
            .any(|s| s.get("chat").and_then(Data::as_str) == Some("d-slow")),
        "late session still recorded in history: {list:?}"
    );

    // Now start seat 2, switch back to `d-slow`, then deliver seat 2's reply.
    let talk2 = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-director-2";
    ws.send(
        talk2,
        talk2,
        Data::map([("msg", "send".into()), ("value", "Second take".into())]),
    );
    ws.send(
        SHELL,
        "app-chat#app-chat",
        Data::map([("pick_session", "d-slow".into())]),
    );
    ws.send(
        "provider:chat",
        talk2,
        Data::map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", "d-second".into()),
            ("cwd", "/mods/window-27".into()),
        ]),
    );
    let active = panel(&ws)
        .get("sessions")
        .and_then(|s| s.get("window-10/director"))
        .and_then(|b| b.get("active"))
        .and_then(Data::as_str)
        .map(str::to_owned);
    assert_eq!(
        active.as_deref(),
        Some("d-slow"),
        "late reply must not hijack the user's picked session"
    );
}

#[test]
fn remote_persona_chat_keeps_persona_instructions() {
    let (_dir, mut ws) = studio_app();
    let mut svc = service();
    if let Data::Map(ref mut fields) = svc {
        fields.insert(
            "bar".into(),
            Data::map([("kept", names(&["window-7", "window-8", "window-10"]))]),
        );
        fields.insert(
            "hosts".into(),
            Data::List(vec![Data::map([
                ("id", "box".into()),
                ("name", "Studio Box".into()),
                ("state", "ready".into()),
                ("agents", names(&["claude"])),
            ])]),
        );
    }
    ws.set_host("chat", svc);

    show(&mut ws, "window-10");
    ws.send(SHELL, "app-chat#app-chat", "side".into());
    let talk = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-director-1";
    ws.send(talk, talk, Data::map([("machine", "box".into())]));
    let _ = ws.take_outbox();
    ws.send(
        talk,
        talk,
        Data::map([("msg", "send".into()), ("value", "Remote review".into())]),
    );
    let outbox = ws.take_outbox();
    let start_msg = outbox
        .iter()
        .find(|(_, _, msg)| msg.get("start").is_some())
        .expect("start sent");
    assert_eq!(start_msg.2.get("host"), Some(&"box".into()));
    let ctx = start_msg
        .2
        .get("context")
        .and_then(Data::as_str)
        .expect("remote context present");
    assert!(
        ctx.contains("another computer than the app"),
        "remote brief included: {ctx}"
    );
    assert!(
        ctx.contains("You are acting as Director."),
        "persona role kept on remote host: {ctx}"
    );
    assert!(
        ctx.contains("Focus on pacing, framing, and story beats."),
        "persona brief kept on remote host: {ctx}"
    );
}

#[test]
fn multibyte_session_title_truncates_on_utf8_boundary() {
    let (_dir, mut ws) = studio_app();
    show(&mut ws, "window-10");
    ws.send(SHELL, "app-chat#app-chat", "side".into());
    let talk = "shell/app-chat#app-chat/agent-chat#talk-app-window-10-director-1";
    let long_cjk = "镜头".repeat(35); // 70 UTF-8 characters (210 bytes)
    ws.send(
        talk,
        talk,
        Data::map([("msg", "send".into()), ("value", long_cjk.as_str().into())]),
    );
    ws.send(
        "provider:chat",
        talk,
        Data::map([
            ("reply", "agent-chat-start".into()),
            ("ok", true.into()),
            ("chat", "d-cjk".into()),
            ("cwd", "/mods/window-28".into()),
        ]),
    );
    let title = panel(&ws)
        .get("sessions")
        .and_then(|s| s.get("window-10/director"))
        .and_then(|b| b.get("list"))
        .and_then(|v| match v {
            Data::List(items) => items.first(),
            _ => None,
        })
        .and_then(|entry| entry.get("title"))
        .and_then(Data::as_str)
        .expect("session title recorded")
        .to_owned();
    assert!(title.ends_with('…'), "truncated with ellipsis: {title}");
    assert!(
        title.chars().count() <= 60,
        "within 60 characters: {} ({title})",
        title.chars().count()
    );
    assert!(
        !title.contains('\u{FFFD}'),
        "no broken UTF-8 sequences: {title}"
    );
}
