//! Click the native permission controls, including discovery and reset.

use {
    super::{Connection, Connections, Service, State, TestAppContext, click, open, until},
    moonframe_connections::{Act, Permission, ToolAction, ToolRules, ToolSettings},
    std::sync::{Arc, Mutex},
};

#[derive(Clone, Default)]
struct Fixture(Arc<Mutex<Option<ToolRules>>>);

impl Service for Fixture {
    fn connections(&self) -> Result<Vec<Connection>, String> {
        let saved = self.0.lock().unwrap().clone();
        let tools = ToolSettings {
            binding: "reviewed".to_owned(),
            command: true,
            names: saved.as_ref().map(|_| vec!["send".to_owned()]),
            rules: Ok(saved.unwrap_or_default()),
        };
        Ok(vec![Connection {
            state: State::Connected,
            on: Some(true),
            everyone: true,
            tools: Some(tools),
            ..Connection::new("docs", "mcp", "Docs")
        }])
    }

    fn act(&self, _: &str, _: Act) -> Result<(), String> {
        Err("unexpected action".to_owned())
    }

    fn configure_tools(&self, id: &str, binding: &str, action: ToolAction) -> Result<(), String> {
        assert_eq!((id, binding), ("docs", "reviewed"));
        let mut saved = self.0.lock().unwrap();
        match action {
            ToolAction::Discover => *saved = Some(ToolRules::default()),
            ToolAction::Default(permission) => saved.as_mut().unwrap().default = permission,
            ToolAction::Override(name, permission) => {
                assert_eq!(name, "send");
                let rules = saved.as_mut().unwrap();
                if let Some(permission) = permission {
                    rules.overrides.insert(name, permission);
                } else {
                    rules.overrides.remove(&name);
                }
            },
        }
        Ok(())
    }
}

#[gpui_kit::test]
fn tool_permissions_apply_to_the_selected_connection(cx: &mut TestAppContext) {
    let connections = Connections::default();
    let fixture = Fixture::default();
    let _added = connections.add("mcp", fixture.clone());
    let (_dir, mut cx) = open(cx, connections);
    click(&mut cx, "discover-tools");
    for (selector, expected) in [
        ("tool-1-Deny", Permission::Deny),
        ("tool-1-Ask", Permission::Ask),
        ("tool-1-Default", Permission::Allow),
        ("tool-0-Ask", Permission::Ask),
        ("tool-1-Allow", Permission::Allow),
    ] {
        until(&mut cx, "tool settings ready", |cx| {
            cx.debug_bounds("tool-1-Deny").is_some() && cx.debug_bounds("tool-pending").is_none()
        });
        click(&mut cx, selector);
        until(&mut cx, selector, |_| {
            fixture
                .0
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .permission("send")
                == expected
        });
    }
}
