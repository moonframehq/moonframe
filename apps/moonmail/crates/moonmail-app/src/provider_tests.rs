use {
    crate::provider::*,
    moonframe::moonframe_core::{AppLayer, Roots, Workspace},
    serde_json::Value,
};

pub(super) fn data(value: Value) -> Data {
    match value {
        Value::Null => Data::Nil,
        Value::Bool(value) => Data::Bool(value),
        Value::Number(value) => value.as_i64().map_or_else(
            || Data::Number(value.as_f64().unwrap_or_default()),
            Data::Integer,
        ),
        Value::String(value) => Data::String(value),
        Value::Array(values) => Data::List(values.into_iter().map(data).collect()),
        Value::Object(values) => {
            Data::map(values.into_iter().map(|(key, value)| (key, data(value))))
        },
    }
}

pub(super) fn ui_workspace() -> Result<Workspace> {
    let toolbox = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../../app");
    Ok(Workspace::open(
        Roots::bundled(
            toolbox,
            Vec::new(),
            AppLayer {
                path: PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/app")),
                keep: vec!["feedback".into()],
            },
        ),
        false,
    ))
}

#[test]
fn linux_title_bar_shares_shell_menu_shortcuts_and_stays_out_of_macos() -> Result<()> {
    use moonframe::moonframe_core::{Node, Platform, Titlebar, WindowState};

    fn menu_props(node: &Node) -> Option<&Data> {
        match node {
            Node::View(view) if view.name == "application-menu" => Some(&view.props),
            Node::Stack(stack) => stack.children.iter().find_map(menu_props),
            _ => None,
        }
    }

    fn has_icon(node: &Node, name: &str) -> bool {
        match node {
            Node::Icon(icon) => icon.name.name() == name,
            Node::Stack(stack) => stack.children.iter().any(|child| has_icon(child, name)),
            _ => false,
        }
    }

    let mut workspace = ui_workspace()?;
    for (platform, titlebar, maximized) in [
        (Platform::Macos, Titlebar::Hidden, false),
        (Platform::Linux, Titlebar::System, false),
        (Platform::Linux, Titlebar::Hidden, false),
        (Platform::Linux, Titlebar::Hidden, true),
        (Platform::Windows, Titlebar::System, false),
        (Platform::Windows, Titlebar::Hidden, false),
        (Platform::Windows, Titlebar::Hidden, true),
    ] {
        workspace.set_window(WindowState {
            platform,
            titlebar,
            maximized,
            ..WindowState::default()
        });
        let tree = workspace.shell().view().context("No shell view")?;
        let controls = platform != Platform::Macos && titlebar == Titlebar::Hidden;
        assert_eq!(has_icon(tree, "window-close"), controls);
        assert_eq!(has_icon(tree, "window-minimize"), controls);
        assert_eq!(has_icon(tree, "window-maximize"), controls && !maximized);
        assert_eq!(has_icon(tree, "window-restore"), controls && maximized);
        let props = menu_props(tree);
        if platform == Platform::Macos {
            assert!(props.is_none());
            continue;
        }
        let props = props.context("Missing Linux application menu")?;
        assert_eq!(
            props
                .get("File")
                .and_then(|items| items.get("New Message"))
                .and_then(Data::as_str),
            Some("secondary-n")
        );
        assert_eq!(
            props
                .get("View")
                .and_then(|items| items.get("Toggle Sidebar"))
                .and_then(Data::as_str),
            Some("secondary-alt-s")
        );
    }
    Ok(())
}

#[test]
fn assistant_sends_only_changed_mail_context() -> Result<()> {
    let mut workspace = ui_workspace()?;
    let mut mail = json!({
        "agent": { "dir": "/demo" },
        "selected": { "summary": { "id": 1, "subject": "Hello", "sender": "A", "address": "a@example.test" } },
        "search": "unread"
    });
    workspace.set_host("mail", data(mail.clone()));
    let instance = "agent-chat#mail-assistant-1";
    let submit = |workspace: &mut Workspace| -> Result<Option<String>> {
        workspace.send(
            "mail-agent",
            instance,
            data(json!({"msg":"send","value":"Tell me more"})),
        );
        let (_, _, prompt) = workspace
            .take_outbox()
            .into_iter()
            .find(|(provider, _, msg)| provider == "chat" && msg.get("prompt").is_some())
            .context("No outgoing Assistant prompt")?;
        Ok(prompt
            .get("context")
            .and_then(Data::as_str)
            .map(str::to_owned))
    };
    workspace.send(
        "provider:chat",
        "mail-agent",
        data(json!({"msg":"chat-started","generation":1,"chat":"one"})),
    );
    let initial = submit(&mut workspace)?.context("No initial context")?;
    assert!(initial.contains("Open email: message 1"));
    assert!(initial.contains("Mail view: search unread"));
    let previous = json!({"kind":{"type":"user","text":format!("<app-context>\n{initial}\n</app-context>\n\nTell me more")}});
    let mut service =
        json!({"chats":[{"id":"one","status":"live","transcript":{"entries":[previous]}}]});
    workspace.set_host("chat", data(service.clone()));
    assert_eq!(submit(&mut workspace)?, None);

    mail["related"] = json!({"anchor":{"id":17}});
    workspace.set_host("mail", data(mail.clone()));
    let pinned = submit(&mut workspace)?.context("Missing pinned correspondence")?;
    assert!(pinned.starts_with("Mail view: correspondence pane pinned to message 17 "));
    assert!(!pinned.contains("Open email:"));
    mail["related"] = Value::Null;
    mail["search"] = json!("flagged");
    workspace.set_host("mail", data(mail.clone()));
    assert_eq!(
        submit(&mut workspace)?.as_deref(),
        Some("Mail view: search flagged")
    );
    mail["search"] = json!("unread");
    mail["selected"]["summary"]["id"] = json!(2);
    workspace.set_host("mail", data(mail.clone()));
    let changed = submit(&mut workspace)?.context("Missing new selection")?;
    assert!(changed.starts_with("Open email: message 2"));
    assert!(!changed.contains("Mail view"));
    // A queued change can be removed before the agent sees it.
    let frame = format!("<app-context>\n{changed}\n</app-context>\n\nSummarize");
    service["chats"][0]["transcript"]["queued"] = json!([{ "text": frame }]);
    workspace.set_host("chat", data(service.clone()));
    assert_eq!(submit(&mut workspace)?, Some(changed));
    // Reselect the delivered email while a different one is queued. The agent
    // needs email 1 again in case the queued prompt runs before this follow-up.
    mail["selected"]["summary"]["id"] = json!(1);
    workspace.set_host("mail", data(mail.clone()));
    assert_eq!(submit(&mut workspace)?.as_deref(), initial.lines().next());

    mail["selected"]["summary"]["id"] = json!(2);
    workspace.set_host("mail", data(mail.clone()));
    // Once delivered, this partial update replaces the open email only.
    service["chats"][0]["transcript"]["queued"] = json!([]);
    service["chats"][0]["transcript"]["entries"] = json!([
        previous, {"kind":{"type":"user","text":frame}}
    ]);
    workspace.set_host("chat", data(service));
    assert_eq!(submit(&mut workspace)?, None);
    mail["selected"] = Value::Null;
    workspace.set_host("mail", data(mail));
    assert_eq!(submit(&mut workspace)?.as_deref(), Some("Open email: none"));

    workspace.send(
        "provider:chat",
        "mail-agent",
        data(json!({"msg":"chat-started","generation":1,"chat":"two"})),
    );
    assert!(
        submit(&mut workspace)?
            .context("Missing new chat context")?
            .contains("Mail view: search unread")
    );
    Ok(())
}

#[test]
fn assistant_follows_calendar_view_suggestions_and_context() -> Result<()> {
    let root = tempfile::tempdir()?;
    let folder = tempfile::tempdir()?;
    std::fs::write(
        folder.path().join("studio.ics"),
        include_bytes!("../../../fixtures/caldav/studio.ics"),
    )?;
    let mut mail = Mail::new(root.path().to_owned(), true);
    mail.initialize()?;
    mail.handle(data(
        json!({"action":"calendar_attach","paths":[folder.path()],"anchor":"2026-11-25"}),
    ))?;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while mail.calendar_slot.with(|cal| cal.view.is_none()) {
        mail.poll_calendar_folder()?;
        anyhow::ensure!(std::time::Instant::now() < until, "Calendar load timed out");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    // `app_state` exposes calendar data (including cached events in Year mode),
    // while mutations such as `calendar_invite` stay user-only.
    mail.handle(data(json!({"action":"calendar_jump","mode":"year"})))?;
    let state = mail.calendar_agent_state();
    assert_eq!(state["mode"], "year");
    assert_eq!(state["read_only_folder"], true);
    assert!(
        state["events"]
            .as_array()
            .is_some_and(|events| events.iter().any(|e| e["title"] == "Drawings review")),
        "Year view app_state still exposes cached events for the assistant"
    );
    assert!(AGENT_ACTIONS.contains(&Action::CalendarJump));
    for user_only in [
        Action::CalendarAttach,
        Action::CalendarConnect,
        Action::CalendarInvite,
        Action::CalendarAccept,
        Action::CalendarMailAccept,
    ] {
        assert!(
            !AGENT_ACTIONS.contains(&user_only),
            "{user_only} must stay user-only"
        );
    }
    // Each needs a grant of its own, and naming one is not enough to allow it.
    for action in AGENT_ACTIONS {
        assert!(
            crate::agent::access::app_action_capability(*action).is_some(),
            "{action} has no capability"
        );
    }
    assert!(
        !AGENT_ACTIONS.contains(&Action::Queue),
        "sending asks first"
    );

    let mut workspace = ui_workspace()?;
    workspace.set_host("mail", data(mail.snapshot()?));
    let assistant_tree = |workspace: &Workspace| -> Result<String> {
        let panel = workspace.slot("mail-agent").context("Missing Assistant")?;
        let diag = panel.view_diagnostics("mail-agent");
        anyhow::ensure!(diag.is_empty(), "mail-agent diagnostics: {diag:?}");
        let chat = workspace
            .slot("mail-agent/agent-chat#mail-assistant-1")
            .context("Missing agent-chat instance")?;
        Ok(format!(
            "{:?}",
            chat.view().context("Missing agent-chat view")?
        ))
    };
    let submit = |workspace: &mut Workspace| -> Result<Option<String>> {
        workspace.take_outbox();
        workspace.send(
            "mail-agent",
            "agent-chat#mail-assistant-1",
            data(json!({"msg":"send","value":"What is on my schedule?"})),
        );
        let (_, _, prompt) = workspace
            .take_outbox()
            .into_iter()
            .find(|(provider, _, msg)| provider == "chat" && msg.get("prompt").is_some())
            .context("No outgoing Assistant prompt")?;
        Ok(prompt
            .get("context")
            .and_then(Data::as_str)
            .map(str::to_owned))
    };

    // On Mail, the assistant starts about mail.
    assert!(assistant_tree(&workspace)?.contains("Ask about your mail"));

    // Opening Calendar switches the assistant UI and prompt context to calendar.
    workspace.send("shell", "shell", "calendars".into());
    workspace.send("shell", "shell", "toggle-agent".into());
    let cal_panel = assistant_tree(&workspace)?;
    assert!(cal_panel.contains("Ask about your calendar"));
    assert!(cal_panel.contains("What's on my schedule?"));
    assert!(!cal_panel.contains("Summarize my unread mail"));

    workspace.send(
        "provider:chat",
        "mail-agent",
        data(json!({"msg":"chat-started","generation":1,"chat":"cal-chat"})),
    );
    let year_ctx = submit(&mut workspace)?.context("Missing Year calendar context")?;
    assert!(year_ctx.contains("Active view: calendar"));
    assert!(year_ctx.contains("Calendar view: year view for 2026"));
    assert!(year_ctx.contains("Selected event: none"));
    assert!(year_ctx.contains("Calendar events: November ("));
    assert!(!year_ctx.contains("Open email:"));

    let delivered_year = json!({"kind":{"type":"user","text":format!("<app-context>\n{year_ctx}\n</app-context>\n\nWhat is on my schedule?")}});
    workspace.set_host(
        "chat",
        data(json!({"chats":[{"id":"cal-chat","status":"live","transcript":{"entries":[delivered_year.clone()]}}]})),
    );
    assert_eq!(submit(&mut workspace)?, None);

    // Switching to Month view and selecting an event sends only the changed calendar fields.
    mail.handle(data(json!({"action":"calendar_jump","mode":"month"})))?;
    let month_snapshot = mail.snapshot()?;
    let revision = month_snapshot["calendar"]["revision"]
        .as_str()
        .context("calendar revision")?
        .to_owned();
    let drawings_index = month_snapshot["calendar"]["events"]
        .as_array()
        .context("events")?
        .iter()
        .position(|e| e["title"] == "Drawings review")
        .context("Drawings review")?
        + 1;
    workspace.set_host("mail", data(month_snapshot));
    workspace.send(
        "shell",
        "shell",
        data(json!({"calendar_event": format!("{revision}/{drawings_index}")})),
    );
    let month_ctx = submit(&mut workspace)?.context("Missing Month calendar context")?;
    assert!(!month_ctx.contains("Active view:"));
    assert!(month_ctx.contains("Calendar view: month view for November 2026"));
    assert!(month_ctx.contains("Selected event: ") && month_ctx.contains("Drawings review"));
    assert!(month_ctx.contains("Calendar events: ") && month_ctx.contains("Studio workshop"));

    // Switching back to Mail restores the mail assistant UI and informs the active chat.
    workspace.send("shell", "shell", "mail".into());
    let chat_node = format!(
        "{:?}",
        workspace
            .slot("mail-agent/agent-chat#mail-assistant-1")
            .context("Missing agent-chat")?
            .view()
            .context("Missing agent-chat node")?
    );
    assert!(chat_node.contains("Ask about your mail…"));
    let back_to_mail = submit(&mut workspace)?.context("Missing mail context after switch")?;
    assert!(back_to_mail.contains("Active view: mail"));
    assert!(back_to_mail.contains("Open email:"));
    assert!(back_to_mail.contains("Mail view:"));
    workspace.send("shell", "mail-agent", "new".into());
    let fresh_mail = format!(
        "{:?}",
        workspace
            .slot("mail-agent/agent-chat#mail-assistant-2")
            .context("Missing fresh agent-chat")?
            .view()
            .context("Missing fresh agent-chat view")?
            .snapshot()
            .tree
    );
    assert!(fresh_mail.contains("Ask about your mail"));
    assert!(fresh_mail.contains("Summarize my unread mail"));
    Ok(())
}

#[test]
fn assistant_inspects_delivered_prompts_and_starts_a_fresh_chat() -> Result<()> {
    let mut workspace = ui_workspace()?;
    workspace.set_host(
        "mail",
        data(json!({
            "agent": {"dir": "/demo"}, "search": "current-selection"
        })),
    );
    let started = data(json!({"msg":"chat-started","generation":1,"chat":"old"}));
    workspace.send("provider:chat", "mail-agent", started.clone());
    workspace.set_host("chat", data(json!({"chats":[
        {"id":"other","transcript":{"entries":[{"kind":{"type":"user","text":"different-chat"}}]}},
        {"id":"old","status":"live","transcript":{
            "entries":[
                {"kind":{"type":"user","text":"<app-context>\nMail view: search original-selection\n</app-context>\n\nfirst question"}},
                {"kind":{"type":"agent","text":"assistant-reply"}},
                {"kind":{"type":"user","text":"follow-up question"}}
            ],
            "queued":[{"text":"queued-question"}]
        }}
    ]})));
    let panel = |workspace: &Workspace| -> Result<String> {
        let slot = workspace.slot("mail-agent").context("Missing Assistant")?;
        Ok(format!(
            "{:?}",
            slot.view()
                .context("Missing Assistant view")?
                .snapshot()
                .tree
        ))
    };
    workspace.send("shell", "mail-agent", "prompt".into());
    let history = panel(&workspace)?;
    assert!(
        history
            .find("follow-up question")
            .context("Missing follow-up")?
            < history
                .find("first question")
                .context("Missing original prompt")?
    );
    assert!(history.contains("<app-context>") && history.contains("original-selection"));
    for absent in [
        "current-selection",
        "assistant-reply",
        "queued-question",
        "different-chat",
    ] {
        assert!(!history.contains(absent), "{absent}");
    }

    workspace.send("shell", "mail-agent", "new".into());
    // A delayed notification from the first instance cannot reclaim the panel.
    workspace.send("provider:chat", "mail-agent", started);
    workspace.send("shell", "mail-agent", "prompt".into());
    let empty = panel(&workspace)?;
    assert!(empty.contains("No prompt sent yet."));
    assert!(!empty.contains("original-selection"));
    workspace.send("shell", "mail-agent", "prompt".into());
    workspace.take_outbox();
    workspace.send(
        "mail-agent",
        "agent-chat#mail-assistant-2",
        data(json!({"msg":"send","value":"New question"})),
    );
    let (_, instance, start) = workspace
        .take_outbox()
        .into_iter()
        .find(|(to, _, msg)| to == "chat" && msg.get("start").is_some())
        .context("New chat did not start a session")?;
    assert_eq!(start.get("cwd").and_then(Data::as_str), Some("/demo"));
    workspace.send(
        "provider:chat",
        &instance,
        data(json!({"reply":"agent-chat-start","ok":true,"chat":"fresh"})),
    );
    let (_, _, sent) = workspace
        .take_outbox()
        .into_iter()
        .find(|(to, _, msg)| to == "chat" && msg.get("prompt").is_some())
        .context("First prompt was not sent")?;
    assert_eq!(sent.get("chat").and_then(Data::as_str), Some("fresh"));
    assert_eq!(
        sent.get("prompt").and_then(Data::as_str),
        Some("New question")
    );
    assert!(
        sent.get("context")
            .and_then(Data::as_str)
            .context("Missing fresh mail context")?
            .contains("current-selection")
    );
    workspace.send("shell", "mail-agent", "prompt".into());
    assert!(panel(&workspace)?.contains("Waiting for the conversation transcript"));
    Ok(())
}

pub(super) fn bundled_workspace() -> Result<Workspace> {
    ui_workspace()
}

// keep-sorted start
#[path = "provider_tests_actions.rs"]
mod actions;
#[path = "provider_tests_messages.rs"]
mod messages;
#[path = "provider_tests_workspace.rs"]
mod workspace;
// keep-sorted end
