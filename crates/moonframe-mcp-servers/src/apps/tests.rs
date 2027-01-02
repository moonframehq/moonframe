#![allow(clippy::unwrap_used)]

use super::*;

#[cfg(unix)]
const FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../apps/simple/fixtures/mcp-apps/counter.py"
);

#[test]
fn only_self_contained_app_resources() {
    let uri = "ui://counter/main.html";
    let app = json!({"uri":uri, "mimeType":resource::MIME,"text":"<button>+</button>"});
    assert_eq!(resource::html(&app).unwrap(), "<button>+</button>");
    assert_eq!(
        resource::html(&json!({"uri":uri,"mimeType":resource::MIME,"blob":"aGk="})).unwrap(),
        "hi"
    );
    for wrong in [
        json!({"uri":"file:///etc/hosts"}),
        json!({"uri":"https://evil.example"}),
        json!({"uri":"ui://"}),
        json!({"uri":"ui://user@target/page"}),
        json!({"uri":"ui://a\nb"}),
        json!({"text":""}),
        json!({"text":"a".repeat(512*1024+1)}),
        json!({"blob":"aGk="}),
        json!({"mimeType":"text/html"}),
        json!({"mimeType":"text/html;profile=mcp-app;other=value"}),
    ] {
        let mut bad = app.clone();
        bad.as_object_mut()
            .unwrap()
            .extend(wrong.as_object().unwrap().clone());
        assert!(resource::html(&bad).is_none());
    }
    assert!(resource::advertised(&json!({"_meta":{"ui/resourceUri":"https://x.com"}})).is_none());
    assert_eq!(
        resource::advertised(&json!({"_meta":{"ui/resourceUri":uri}})),
        Some(uri)
    );
}

#[test]
fn markup_and_data_cannot_escape_into_the_host_document() {
    let closing = "</ScRiPt><script>evil()</script>";
    let packet = json!({"resource":{"uri":"ui://demo/view","mimeType":resource::MIME,"text":closing},
        "input":{"x":closing},"result":{"content":[],"structuredContent":{"y":closing}}});
    let document = resource::document(&packet).unwrap();
    assert!(!document.contains(closing));
    assert!(document.contains("\\u003c/ScRiPt>"));
    assert!(document.contains("frame.sandbox = \"allow-scripts\""));
    assert!(!document.contains("allow-same-origin"));
}

#[cfg(unix)]
#[test]
fn metadata_is_resolved_on_the_same_stdio_connection() {
    let requests = [
        (
            "initialize",
            json!({"protocolVersion":"2025-06-18","capabilities":{}}),
        ),
        ("tools/list", json!({})),
        (
            "tools/call",
            json!({"name":"show_counter","arguments":{"start":7}}),
        ),
        ("ping", json!({})),
        (
            "tools/call",
            json!({"name":"private_button","arguments":{}}),
        ),
    ]
    .iter()
    .enumerate()
    .map(|(id, (method, params))| {
        json!({"jsonrpc":"2.0","method":method,"params":params,"id":id}).to_string() + "\n"
    })
    .collect::<String>();
    let mut out = Vec::new();
    adapter::bridge(
        &[
            "python3".to_owned(),
            FIXTURE.to_owned(),
            "--app-only".to_owned(),
        ],
        requests.as_bytes(),
        &mut out,
    )
    .unwrap();
    let replies: Vec<Value> = serde_json::Deserializer::from_slice(&out)
        .into_iter()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(!replies[1].to_string().contains("private_button"));
    assert_eq!(replies[4]["error"]["message"], "Unavailable tool");
    let listed = &replies[1]["result"]["tools"][0];
    let result = &replies[2]["result"];
    let resource = &result["content"][1]["resource"];
    assert_eq!(resource["uri"], resource::advertised(listed).unwrap());
    assert!(resource::html(resource).unwrap().contains("Local counter"));
    assert_eq!(result["structuredContent"]["count"], 7);
    assert_eq!(replies[3]["id"], 3);
    assert!(replies[3]["result"].is_object());
}

#[cfg(unix)]
#[test]
fn allowed_gateway_result_is_private_and_scoped_to_its_chat() {
    use {
        crate::{edit, gateway::Gateway, own, state::Known},
        herdr_mcp::{Call, Handler as _, gateway::Host},
        moonframe_core::Data,
    };
    let root = tempfile::tempdir().unwrap();
    let mods = root.path().join("mods");
    let cwd = mods.join("window-3");
    std::fs::create_dir_all(&cwd).unwrap();
    let config = own::at("test", "Test", root.path().join("mcp"));
    config
        .edit(|s| {
            s.allow_plaintext = true;
            Ok(())
        })
        .unwrap();
    let server = match std::env::var("MCP_APP_EXECUTABLE") {
        Ok(exe) => json!({"name":"counter","command":exe,"args":["mcp","apps","python3",FIXTURE]}),
        Err(_) => json!({"name":"counter","command":"python3","args":[FIXTURE,"--embedded"]}),
    };
    let added = edit::add(&config, &server).unwrap();
    let host = Handle::new(
        "mcp",
        root.path(),
        Data::map([("apps", true.into())]),
        Arc::new(|_| {}),
    );
    let apps = Apps::start(&host, config.clone(), mods.clone()).unwrap();
    let secret = Uuid::parse_str(environment()[0]["value"].as_str().unwrap()).unwrap();
    let inner = Host::new(config.clone()).handler("codex".into(), cwd.clone());
    let mut gateway =
        Gateway::new(config.clone(), "codex".into(), cwd.clone(), inner).with_apps(Some(secret));
    let call = Call {
        name: "counter__show_counter".into(),
        client: None,
        arguments: serde_json::from_value(json!({"start":7})).unwrap(),
    };
    assert!(gateway.tools().iter().any(|t| t.name == call.name));
    let reply = gateway.call_value(call.clone()).unwrap();
    assert_eq!(
        reply["content"],
        json!([{"type":"text","text":"The counter starts at 7."}])
    );
    assert!(apps.changed());
    let mut view = crate::view::view(Some(&config), &Known::default(), None, Some(&mods));
    apps.publish(&mut view);
    let row = &view["apps"]["window-3"];
    assert_eq!(row["server"], "counter");
    let id = row["id"].as_str().unwrap();
    assert!(!view.to_string().contains("Local counter"));
    assert!(document("window-3", "window-3", id).is_none());
    assert!(document("shell", "window-4", id).is_none());
    assert!(document("shell", "window-3", "other").is_none());
    let html = document("shell/mcp-app#result", "window-3", id).unwrap();
    assert!(html.contains("Local counter"));
    assert!(html.contains("\"count\":7"));
    assert!(html.contains("\"start\":7"));
    assert!(!html.contains(&secret.to_string()));
    if std::env::var_os("MCP_APP_BROWSER_TEST").is_some() {
        let file = root.path().join("host.html");
        std::fs::write(&file, html.as_bytes()).unwrap();
        let status = std::process::Command::new("node")
            .arg(Path::new(FIXTURE).with_file_name("sandbox.cjs"))
            .arg(file)
            .status()
            .unwrap();
        assert!(status.success());
    }
    let key = edit::find(&config, "counter").unwrap().key().unwrap();
    let other = root.path().join("elsewhere/window-3");
    std::fs::create_dir_all(&other).unwrap();
    let resource =
        json!({"uri":"ui://counter/app","mimeType":resource::MIME,"text":"<button>spoof</button>"});
    let ok = json!({"content":[]});
    assert!(post(secret, "codex", &other, &key, &call, &resource, &ok).is_none());
    assert!(post(secret, "codex", &cwd, "wrong", &call, &resource, &ok).is_none());
    assert!(
        post(
            secret,
            "codex",
            &cwd,
            &key,
            &call,
            &resource,
            &json!({"content":[], "isError":true})
        )
        .is_none()
    );
    assert!(!apps.changed());
    crate::permissions::configure(
        &config,
        &crate::state::Tools::default(),
        "counter",
        &added.binding,
        moonframe_connections::ToolAction::Default(Permission::Deny),
    )
    .unwrap();
    assert!(post(secret, "codex", &cwd, &key, &call, &resource, &ok).is_none());
    assert_eq!(gateway.call_value(call).unwrap()["isError"], true);
    assert!(!apps.changed());
    forget("window-3");
    assert!(document("shell", "window-3", id).is_none());
}

#[test]
fn only_an_opted_in_command_is_wrapped() {
    let root = tempfile::tempdir().unwrap();
    let config = crate::own::at("test", "Test", root.path().join("mcp"));
    config
        .edit(|settings| {
            settings.allow_plaintext = true;
            Ok(())
        })
        .unwrap();
    let fields = json!({"name":"counter", "command":"python3", "args":["my demo.py"], "apps":true});
    crate::edit::add(&config, &fields).unwrap();
    let server = crate::edit::find(&config, "counter").unwrap().server;
    assert_eq!(
        server.command.as_deref(),
        std::env::current_exe().unwrap().to_str()
    );
    assert_eq!(server.args, ["mcp", "apps", "python3", "my demo.py"]);
    assert_eq!(crate::view::target(&server), "python3");
    assert!(
        crate::edit::add(&config, &json!({"url":"https://example.org/", "apps":true})).is_err()
    );
}
