use super::*;

const PROTOCOL: &str = include_str!("../../../../plans/scheduler-protocol.md");
const ARCHITECTURE: &str = include_str!("../../../../plans/scheduler.md");

#[test]
fn catalog_schemas_and_role_visibility() -> Result<()> {
    let catalog = Catalog::load()?;
    let denied =
        json!({"ok":false,"error":{"code":"denied","message":"Grant required.","retryable":false}});
    for (name, (tool, _, output)) in &catalog.0 {
        let agent = Role::Agent.permits(name);
        let receiver = Role::Receiver.permits(name);
        assert!(agent || receiver, "unreachable tool {name}");
        assert_eq!(agent && receiver, name == "schedule_events");
        assert!(!name.contains("approve"));
        for key in ["inputSchema", "outputSchema"] {
            assert_eq!(tool[key]["type"], "object", "{name} {key}");
            assert!(
                jsonschema::draft202012::meta::is_valid(&tool[key]),
                "{name} {key}"
            );
        }
        assert!(output.is_valid(&denied), "{name}");
    }
    Ok(())
}

// Keep the preceding text so a standalone structured reply can be matched
// to its request by the number in the caption.
fn examples(markdown: &str) -> impl Iterator<Item = (&str, &str, &str)> {
    let mut parts = markdown.split("```");
    std::iter::from_fn(move || {
        let caption = parts.next()?.trim_end();
        let (language, body) = parts.next()?.split_once('\n')?;
        Some((caption, language.trim(), body.trim()))
    })
}

#[test]
fn documented_requests_and_replies_match_the_daemon() -> Result<()> {
    let catalog = Catalog::load()?;
    let mut calls = BTreeMap::new();
    let mut replies = BTreeMap::new();
    for (caption, language, body) in examples(PROTOCOL) {
        if language == "json" {
            let (_, number) = caption
                .rsplit_once("result for request ")
                .context("missing request number")?;
            let id = number.trim_end_matches(':').parse::<u64>()?;
            let data: V = serde_json::from_str(body)?;
            assert!(replies.insert(id, data).is_none());
            continue;
        }
        if language != "jsonl" {
            continue;
        }
        for line in body.lines() {
            let frame = wire::parse(line.as_bytes())?;
            assert_eq!(frame["jsonrpc"], "2.0");
            if frame["method"] == "tools/call" {
                let id = frame["id"].as_u64().context("missing call ID")?;
                let params = &frame["params"];
                let name = text(params, "name");
                let (_, input, _) = catalog
                    .0
                    .get(name)
                    .with_context(|| format!("unknown tool {name}"))?;
                assert!(input.is_valid(&params["arguments"]), "{name} request {id}");
                assert!(calls.insert(id, params.clone()).is_none());
                continue;
            }
            let reply = &frame["result"];
            let Some(data) = reply.get("structuredContent") else {
                continue;
            };
            let id = frame["id"].as_u64().context("missing reply ID")?;
            let copy: V = serde_json::from_str(text(&reply["content"][0], "text"))?;
            assert_eq!(copy, *data);
            assert_eq!(reply["isError"], data["ok"] == false);
            assert!(replies.insert(id, data.clone()).is_none());
        }
    }
    for (id, data) in &replies {
        let name = text(&calls[id], "name");
        assert!(catalog.0[name].2.is_valid(data), "{name} reply {id}");
    }

    let args = |id| &calls[&id]["arguments"];
    let result = |id| &replies[&id]["data"];
    let event = &result(11)["items"][0];
    assert_eq!(result(4)["job_id"], event["job_id"]);
    assert_eq!(event["delivery_id"], args(23)["delivery_id"]);
    assert_eq!(result(25)["dispatch_id"], args(26)["dispatch_id"]);
    assert_eq!(args(26)["dispatch_id"], args(27)["dispatch_id"]);
    assert_eq!(args(26)["turn_id"], args(27)["turn_id"]);
    assert_eq!(
        args(3)["instruction"],
        result(25)["delivery"]["instruction"]
    );

    for (id, field, value) in [
        (3, "approved", Some(json!(true))),
        (3, "callback_url", Some(json!("https://example.com/"))),
        (3, "interval_seconds", Some(json!(0))),
        (25, "lease_id", None),
        (27, "turn_id", None),
        (27, "state", Some(json!("approved"))),
    ] {
        let name = text(&calls[&id], "name");
        let mut changed = args(id).clone();
        let fields = changed.as_object_mut().context("expected tool arguments")?;
        match value {
            Some(v) => {
                fields.insert(field.into(), v);
            },
            None => {
                fields.remove(field);
            },
        }
        assert!(
            !catalog.0[name].1.is_valid(&changed),
            "{name} accepted invalid {field}"
        );
    }
    Ok(())
}

#[test]
fn documented_plan_and_wake_obey_proposal_limits() -> Result<()> {
    let catalog = Catalog::load()?;
    let input = &catalog.0["schedule_propose"].1;
    let mut objects = examples(ARCHITECTURE)
        .filter(|(_, language, _)| *language == "json")
        .map(|(_, _, body)| serde_json::from_str::<V>(body));
    let wake = objects.next().context("missing wake")??;
    let plan = objects.next().context("missing plan")??;
    let mut proposal = json!({"request_id":"r","plan":plan});
    assert!(input.is_valid(&proposal));
    proposal["plan"]["trigger"]["time"] = json!("27:30");
    assert!(!input.is_valid(&proposal));
    proposal["plan"] = plan;
    proposal["plan"]["delivery"] = wake;
    assert!(input.is_valid(&proposal));
    proposal["plan"]["delivery"]["limits"]["turns"] = json!(2);
    assert!(!input.is_valid(&proposal));
    Ok(())
}
