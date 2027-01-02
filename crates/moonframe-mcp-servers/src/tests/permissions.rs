//! Settings through the service, execution through the gateway, without the
//! user's list, desktop, credentials, or any network service.

use {
    super::*,
    crate::{connected::Servers, gateway::Gateway, permissions},
    herdr_mcp::{Call, Handler, Tool, ToolResult, UnknownTool},
    moonframe_connections::{Permission, Service as _, ToolAction, ToolSettings},
    std::sync::atomic::{AtomicUsize, Ordering},
};
#[cfg(unix)]
use {crate::approval, herdr_mcp::gateway::Host, std::sync::atomic::AtomicBool};

fn row(service: &Servers, name: &str) -> ToolSettings {
    service
        .connections()
        .unwrap()
        .into_iter()
        .find(|row| row.id == name)
        .unwrap()
        .tools
        .unwrap()
}

fn call(name: &str) -> Call {
    Call {
        name: format!("docs__{name}"),
        arguments: serde_json::from_value(json!({"query":"hello"})).unwrap(),
        client: None,
    }
}

fn gateway<H: Handler>(harness: &Harness, inner: H) -> Gateway<H> {
    Gateway::new(
        harness.provider.config.clone(),
        "codex".into(),
        harness.provider.mods.as_ref().unwrap().join("window-1"),
        inner,
    )
}

struct Counter(Arc<AtomicUsize>);

impl Handler for Counter {
    fn tools(&mut self) -> Vec<Tool> {
        Vec::new()
    }

    fn call(&mut self, _: Call) -> Result<ToolResult, UnknownTool> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(ToolResult::text("ran"))
    }
}

fn setup() -> (Harness, Servers, String) {
    let mut harness = Harness::new();
    harness.send("shell", json!({"add":{"name":"docs","command":"example"}}));
    let service = harness.provider.servers(&harness.host);
    let binding = row(&service, "docs").binding;
    (harness, service, binding)
}

#[test]
fn rules_are_bound_to_the_reviewed_target_and_fail_closed_on_corruption() {
    let (mut harness, service, binding) = setup();
    let calls = Arc::new(AtomicUsize::default());
    let mut handler = gateway(&harness, Counter(calls.clone()));
    assert!(!handler.call(call("send")).unwrap().is_error);
    let deny = ToolAction::Default(Permission::Deny);
    service
        .configure_tools("docs", &binding, deny.clone())
        .unwrap();
    assert!(handler.call(call("send")).unwrap().is_error);
    let key = edit::find(&service.config, "docs").unwrap().key().unwrap();
    harness.send("shell", json!({"remove":"docs"}));
    assert_eq!(
        permissions::Rules::read(&service.config)
            .unwrap()
            .permission(&key, "send"),
        Permission::Allow
    );
    harness.send(
        "shell",
        json!({"add":{"name":"docs","command":"replacement"}}),
    );
    assert!(service.configure_tools("docs", &binding, deny).is_err());
    assert_eq!(
        row(&service, "docs").rules.unwrap().default,
        Permission::Allow
    );
    std::fs::write(permissions::path(&service.config), b"not JSON").unwrap();
    assert!(row(&service, "docs").rules.is_err());
    assert!(handler.call(call("send")).unwrap().is_error);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[cfg(unix)]
#[test]
fn ask_requires_a_new_yes_and_never_overrides_a_chat_switch() {
    let (mut harness, service, binding) = setup();
    let calls = Arc::new(AtomicUsize::default());
    let mut handler = gateway(&harness, Counter(calls.clone()));
    service
        .configure_tools("docs", &binding, ToolAction::Default(Permission::Ask))
        .unwrap();
    assert!(handler.call(call("send")).unwrap().is_error, "no dialog");
    let (tx, rx) = std::sync::mpsc::channel();
    let decisions = Mutex::new([true, false].into_iter());
    let _listener = approval::listen(service.config.clone(), move |request| {
        tx.send(request).unwrap();
        decisions.lock().unwrap().next().unwrap()
    })
    .unwrap();
    for denied in [false, true] {
        let result = handler.call(call("send")).unwrap();
        assert_eq!(result.is_error, denied);
        let question = rx.try_recv().unwrap();
        assert_eq!(question.tool, "send");
        assert_eq!(question.server, "docs");
        assert_eq!(question.agent, "codex");
        assert_eq!(question.window.as_deref(), Some("window-1"));
        assert_eq!(question.arguments, r#"{"query":"hello"}"#);
    }
    harness.send(
        "shell",
        json!({"switch":"docs","chat":"window-1","on":false}),
    );
    assert!(handler.call(call("send")).unwrap().is_error);
    assert!(rx.try_recv().is_err());
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[cfg(unix)]
#[test]
fn cancellation_and_revocation_while_asking_stop_dispatch() {
    let (harness, service, binding) = setup();
    let calls = Arc::new(AtomicUsize::default());
    let mut handler = gateway(&harness, Counter(calls.clone()));
    service
        .configure_tools("docs", &binding, ToolAction::Default(Permission::Ask))
        .unwrap();
    let cancelled = Arc::new(AtomicBool::new(false));
    handler.begin_request(cancelled.clone());
    let _listener = approval::listen(service.config.clone(), move |_| {
        if !cancelled.swap(true, Ordering::SeqCst) {
            return true;
        }
        service
            .configure_tools("docs", &binding, ToolAction::Default(Permission::Deny))
            .unwrap();
        true
    })
    .unwrap();
    assert!(handler.call(call("send")).unwrap().is_error);
    handler.end_request();
    handler.begin_request(Arc::default());
    assert!(handler.call(call("send")).unwrap().is_error);
    assert_eq!(calls.load(Ordering::SeqCst), 0);
}

// A real stdio upstream records every invocation, including ones the
// gateway might accidentally forward and then hide from the caller.
#[cfg(unix)]
#[test]
fn discovered_tools_are_independent_persistent_and_enforced_on_cached_calls() {
    let mut harness = Harness::new();
    let marker = harness._dir.path().join("invocations");
    let program = r#"
import json,sys
for line in sys.stdin:
    q = json.loads(line)
    if "id" not in q: continue
    if q["method"] == "initialize":
        result = {"protocolVersion":"2025-06-18"}
    elif q["method"] == "tools/list":
        result = {"tools":[{"name":t,"inputSchema":{"type":"object"}} for t in ("read","send__now")]}
    else:
        with open(sys.argv[1],"a") as out: print(q["params"]["name"],file=out)
        result = {"content":[{"type":"text","text":"ok"}],"extra":"preserved"}
    print(json.dumps({"jsonrpc":"2.0","id":q["id"],"result":result}),flush=True)
"#;
    harness.send(
        "shell",
        json!({"add":{"name":"docs","command":"python3","args":["-c",program,marker]}}),
    );
    let service = harness.provider.servers(&harness.host);
    let before = row(&service, "docs");
    assert!(before.command && before.names.is_none());
    let change = |action| {
        service
            .configure_tools("docs", &before.binding, action)
            .unwrap()
    };
    change(ToolAction::Discover);
    assert_eq!(row(&service, "docs").names.unwrap(), ["read", "send__now"]);
    let cwd = harness.provider.mods.as_ref().unwrap().join("window-1");
    let inner = Host::new(service.config.clone()).handler("codex".into(), cwd);
    let mut handler = gateway(&harness, inner);
    assert!(
        handler
            .tools()
            .iter()
            .any(|tool| tool.name == "docs__send__now")
    );
    let revision = handler.tools_revision();
    change(ToolAction::Override(
        "send__now".into(),
        Some(Permission::Deny),
    ));
    assert_ne!(revision, handler.tools_revision());
    assert!(
        !handler
            .tools()
            .iter()
            .any(|tool| tool.name == "docs__send__now")
    );
    assert!(handler.call(call("send__now")).unwrap().is_error);
    assert!(!marker.exists());
    assert_eq!(
        handler.call_value(call("read")).unwrap()["extra"],
        "preserved"
    );
    change(ToolAction::Override("read".into(), Some(Permission::Ask)));
    let _listener = approval::listen(service.config.clone(), |call| call.tool == "read").unwrap();
    assert!(!handler.call(call("read")).unwrap().is_error);
    assert!(handler.call(call("send__now")).unwrap().is_error);
    change(ToolAction::Default(Permission::Deny));
    change(ToolAction::Override("read".into(), Some(Permission::Allow)));
    let reopened = own::at(
        "test",
        "Test",
        service.config.path().parent().unwrap().to_owned(),
    );
    let key = edit::find(&reopened, "docs").unwrap().key().unwrap();
    let saved = permissions::Rules::read(&reopened).unwrap();
    assert_eq!(saved.permission(&key, "new_tool"), Permission::Deny);
    assert_eq!(saved.permission(&key, "read"), Permission::Allow);
    assert!(!handler.call(call("read")).unwrap().is_error);
    change(ToolAction::Override("read".into(), None));
    assert!(handler.call(call("read")).unwrap().is_error);
    assert_eq!(
        std::fs::read_to_string(marker).unwrap(),
        "read\nread\nread\n"
    );
}

/// Compare the same cached upstream call with and without the permission
/// wrapper. No network or real user data is involved.
#[test]
#[ignore = "measurement"]
fn gateway_permission_cost() {
    let (harness, service, binding) = setup();
    let mut direct = Counter(Arc::default());
    let mut checked = gateway(&harness, Counter(Arc::default()));
    let measure = |handler: &mut dyn Handler| {
        let request = call("send");
        let now = std::time::Instant::now();
        for _ in 0..1000 {
            std::hint::black_box(handler.call_value(request.clone()).unwrap());
        }
        now.elapsed() / 1000
    };
    let before = measure(&mut direct);
    let allowed = measure(&mut checked);
    service
        .configure_tools("docs", &binding, ToolAction::Default(Permission::Deny))
        .unwrap();
    let denied = measure(&mut checked);
    println!("No-op upstream per call: direct {before:?}, allow {allowed:?}, deny {denied:?}");
}
