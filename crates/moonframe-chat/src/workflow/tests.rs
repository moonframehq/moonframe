use {super::*, std::os::unix::fs::PermissionsExt};

fn sample() -> Value {
    json!({"version":1,"title":"Review","instructions":"{{owner}}: {{topic=apple}} for {{owner}}",
        "fields":["summary"],"retries":1})
}

#[test]
fn parameters_are_single_pass_and_import_is_data_only() -> Result<()> {
    let mut raw = sample();
    let spec = Spec::parse(&raw.to_string())?;
    let input = [("owner".into(), "{{topic=pear}}".into())].into();
    assert!(
        spec.prompt(&input)?
            .contains("{{topic=pear}}: apple for {{topic=pear}}")
    );
    assert!(spec.prompt(&Default::default()).is_err());
    assert!(spec.prompt(&[("extra".into(), "x".into())].into()).is_err());
    for value in [
        json!({"version":2}),
        json!({"command":"bad"}),
        json!({"seed":"saved-1"}),
        json!({"retries":4}),
        json!({"instructions":"{{unclosed"}),
    ] {
        let mut bad = sample();
        if let (Some(map), Some(extra)) = (bad.as_object_mut(), value.as_object()) {
            map.extend(extra.clone());
        }
        assert!(Spec::parse(&bad.to_string()).is_err());
    }
    raw["instructions"] = json!("!echo test");
    assert!(
        !Spec::parse(&raw.to_string())?
            .prompt(&Default::default())?
            .starts_with('!')
    );
    Ok(())
}

#[test]
fn failed_checks_only_retry_the_answer() -> Result<()> {
    let spec = Spec::parse(&sample().to_string())?;
    let mut attempts = 0;
    let value = cli::checked(&spec, "Do this", &mut attempts, |text| {
        if text == "Do this" {
            return Ok("{}".into());
        }
        assert!(!text.contains("Do this"));
        Ok(r#"{"summary":"done"}"#.into())
    })?;
    assert_eq!(value["output"]["summary"], "done");
    assert_eq!(attempts, 2);
    attempts = 0;
    assert!(cli::checked(&spec, "Run", &mut attempts, |_| Ok("invalid".into())).is_err());
    assert_eq!(attempts, 2);
    attempts = 0;
    assert!(cli::checked(&spec, "Run", &mut attempts, |_| bail!("unknown outcome")).is_err());
    assert_eq!(attempts, 1);
    Ok(())
}

#[test]
fn saves_are_private_revision_checked_and_share_only_the_spec() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path().join("library");
    let shared = Shared::default();
    let call = |r: Value| handle(&dir, &shared, &r);
    let list =
        call(json!({"op":"save","spec":sample(),"seed":{"id":"saved-42","created":"1234"}}))?;
    assert_eq!(fs_mode(&dir.join("library.json"))?, 0o600);
    let id = &list["items"][0]["id"];
    let open = call(json!({"op":"open","id":id}))?;
    assert_eq!(open["item"]["seed"]["id"], "saved-42");
    let preview = call(json!({"op":"prepare","id":id,"revision":1,"values":{"owner":"private"}}))?;
    assert!(preview.to_string().contains("private"));
    let export = call(json!({"op":"share","id":id,"revision":1}))?;
    assert!(!export.to_string().contains("private"));
    assert!(!export.to_string().contains("saved-42"));
    let imported = call(json!({"op":"import","text":export["text"]}))?;
    assert_eq!(imported["spec"], open["item"]["spec"]);
    call(json!({"op":"save","spec":sample(),"id":id,"revision":1}))?;
    assert!(call(json!({"op":"delete","id":id,"revision":1})).is_err());
    call(json!({"op":"delete","id":id,"revision":2}))?;
    assert!(library::read(&dir)?.is_empty());
    Ok(())
}

fn fs_mode(path: &Path) -> Result<u32> {
    Ok(path.metadata()?.permissions().mode() & 0o777)
}

#[test]
fn a_saved_draft_excludes_hidden_context_tools_files_and_automatic_messages() -> Result<()> {
    use herdr_chat_protocol::{Entry, EntryId, Transcript};
    let shared = Shared::default();
    let mut chat =
        crate::Chat::starting("one".into(), "shell".into(), "claude".into(), String::new());
    let mut tr = Transcript::new("Claude");
    let user = |text: String, files| EntryKind::User {
        text,
        files,
        note: Some("private note".into()),
        guest: None,
    };
    for (id, kind) in (1..).zip([
        user(
            moonframe_chat_view::frame("hidden", "Review {{project}}"),
            0,
        ),
        EntryKind::Agent {
            text: "private answer".into(),
        },
        user(auto::tell(auto::Sender::Auto, "follow-up"), 0),
        user(poke::poke("plugin", "sent by a plugin"), 0),
        user(scheduled::prompt("job", "private schedule", &"output"), 0),
        user("private attachment".into(), 1),
    ]) {
        tr.entries.push(Entry {
            id: EntryId(id),
            kind,
        });
    }
    chat.transcript = Some(tr);
    lock(&shared).chats.push(chat);
    let value = draft(&shared, "one")?;
    assert_eq!(value["spec"]["instructions"], "Review {{project}}");
    assert!(!value.to_string().contains("private"));
    assert!(!value.to_string().contains("hidden"));
    lock(&shared).chats[0].owner = "other".into();
    assert!(draft(&shared, "one").is_err());
    Ok(())
}

#[test]
fn only_the_library_receives_the_requested_preview() -> Result<()> {
    use {
        crate::tests::{chats, message, replies},
        moonframe_providers::Native,
    };
    let temp = tempfile::tempdir()?;
    let (mut app, host, seen) = chats(
        temp.path(),
        r#"{"store":"STORE","starters":["shell"],"workflows":"shell"}"#,
    );
    let request = json!({"workflow":{"op":"import","text":sample().to_string(),"ticket":"dialog"}})
        .to_string();
    for from in [
        "shell",
        "shell#other/workflow-library#library",
        "window-2/workflow-library#library",
    ] {
        app.receive(&host, from, message(&request));
    }
    assert!(
        replies(&seen)
            .iter()
            .all(|r| r.get("workflow_reply").is_none())
    );
    app.receive(&host, PAGE, message(&request));
    let replies = replies(&seen);
    let reply = replies.last().context("No private workflow reply")?;
    assert_eq!(reply["workflow_reply"], "import");
    assert_eq!(reply["ticket"], "dialog");
    assert_eq!(
        reply["data"]["spec"]["instructions"],
        sample()["instructions"]
    );
    Ok(())
}
