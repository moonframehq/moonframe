//! Exercise the shipped Luau mod with published data, without reading credentials.

use {
    super::*,
    moonframe_core::{Action, Node, Popover, Scroll, Workspace},
    std::fs,
};

fn app(data: &Value) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in [
        (
            "main.luau",
            "return mod { view = function() return ui.region 'status' end }",
        ),
        (
            "mods/usage/main.luau",
            include_str!("../../../../examples/plugins/usage/mods/usage/main.luau"),
        ),
        (
            "components/usage-chip.luau",
            include_str!("../../../../examples/plugins/usage/components/usage-chip.luau"),
        ),
        (
            "components/usage-bar.luau",
            include_str!("../../../../app/components/usage-bar.luau"),
        ),
        (
            "components/avatar.luau",
            include_str!("../../../../app/components/avatar.luau"),
        ),
        (
            "components/context-menu.luau",
            include_str!("../../../../app/components/context-menu.luau"),
        ),
        (
            "components/kbd.luau",
            include_str!("../../../../app/components/kbd.luau"),
        ),
        (
            "components/menu.luau",
            include_str!("../../../../app/components/menu.luau"),
        ),
        (
            "components/pill.luau",
            include_str!("../../../../app/components/pill.luau"),
        ),
        (
            "components/status-dot.luau",
            include_str!("../../../../app/components/status-dot.luau"),
        ),
    ] {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let mut workspace = Workspace::open(dir.path(), false);
    workspace.set_host("usage", moonframe_providers::from_json(data).unwrap());
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    (dir, workspace)
}

fn sheet(workspace: &Workspace) -> &Popover {
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
    // Around the whole widget, and around the menu that sizes it.
    let view = workspace.slot("usage").unwrap().view().unwrap();
    nodes(view)
        .into_iter()
        .find_map(|node| match node {
            Node::Popover(popover) => Some(popover),
            _ => None,
        })
        .unwrap_or_else(|| panic!("usage is inaccessible: {view:?}"))
}

fn nodes(node: &Node) -> Vec<&Node> {
    let mut found = vec![node];
    match node {
        Node::Stack(stack) => found.extend(stack.children.iter().flat_map(nodes)),
        Node::Popover(popover) => found.extend(popover.anchor.iter().flat_map(nodes)),
        _ => {},
    }
    found
}

fn has_text(node: &Node, expected: &str) -> bool {
    nodes(node)
        .iter()
        .any(|node| matches!(node, Node::Text(text) if text.text == expected))
}

fn open(workspace: &mut Workspace) {
    let action = sheet(workspace)
        .anchor
        .iter()
        .flat_map(nodes)
        .find_map(|node| match node {
            Node::Stack(stack) => stack.action.clone(),
            _ => None,
        })
        .expect("no clickable status widget");
    let Action::Send { to, msg } = action else {
        panic!("expected a message");
    };
    workspace.send("usage", to.as_deref().unwrap_or("usage"), msg);
    assert!(sheet(workspace).open);
}

/// What the mod asked its provider since last looked at.
fn asked(workspace: &mut Workspace) -> Vec<Data> {
    workspace
        .take_outbox()
        .into_iter()
        .filter(|(provider, ..)| provider == "usage")
        .map(|(_, _, message)| message)
        .collect()
}

#[test]
fn opening_the_sheet_asks_for_fresh_countdowns_and_closing_it_does_not() {
    let (_dir, mut workspace) = app(&two("codex"));
    asked(&mut workspace);
    open(&mut workspace);
    assert_eq!(asked(&mut workspace), [Data::from("show")]);
    workspace.send("usage", "usage", Data::from("close"));
    assert!(!sheet(&workspace).open);
    assert!(asked(&mut workspace).is_empty());
}

fn refresh_is_reachable(popover: &Popover) {
    assert!(nodes(&popover.content).iter().any(|node| {
        matches!(node, Node::Item(item) if item.action == Some(Action::Send {
            to: Some("provider:usage".into()),
            msg: Data::from("refresh"),
        }))
    }));
}

fn published(reading: Reading, config: &UsageConfig) -> Value {
    publish::usage(
        &Usage::showing(Host::Local, vec![reading]),
        config,
        Some(&Host::Local),
    )
}

#[test]
fn configured_provider_without_numbers_can_open_its_error_and_refresh() {
    let provider = registry::find("openrouter").unwrap();
    let config = UsageConfig {
        show_providers: vec![provider.id().into()],
        ..UsageConfig::default()
    };
    let data = published(
        Reading {
            provider,
            report: None,
            error: Some(Error::NotSignedIn.into()),
            access: None,
        },
        &config,
    );
    assert_eq!(data["headline"], json!([]));
    let (_dir, mut workspace) = app(&data);
    open(&mut workspace);
    let popover = sheet(&workspace);
    assert!(has_text(
        &popover.content,
        "No sign-in found on this host. Set it up under [usage.providers] in the config."
    ));
    refresh_is_reachable(popover);
}

#[test]
fn a_host_failure_without_providers_can_open_and_retry() {
    let data = json!({
        "host": "ssh:box", "busy": false, "providers": [], "headline": [],
        "error": "SSH connection failed",
    });
    let (_dir, mut workspace) = app(&data);
    open(&mut workspace);
    let popover = sheet(&workspace);
    assert!(has_text(&popover.content, "SSH connection failed"));
    refresh_is_reachable(popover);
}

#[test]
fn balance_only_accounts_show_the_balance_in_the_status_bar() {
    let provider = registry::find("openrouter").unwrap();
    let report = Report::new(provider, Account::default(), vec![]).with_balances([Balance::new(
        Text::service("Credits"),
        60.,
        Unit::Currency("USD".into()),
    )
    .out_of(100.)]);
    let data = published(
        Reading {
            provider,
            report: Some(report),
            error: None,
            access: None,
        },
        &UsageConfig::default(),
    );
    let (_dir, mut workspace) = app(&data);
    let popover = sheet(&workspace);
    assert!(
        popover
            .anchor
            .iter()
            .any(|node| has_text(node, "Credits: $60.00 of $100.00"))
    );
    assert!(
        !popover
            .anchor
            .iter()
            .any(|node| has_text(node, "Allow access"))
    );
    open(&mut workspace);
    assert!(has_text(&sheet(&workspace).content, "$60.00 of $100.00"));
}

#[test]
fn access_only_accounts_still_offer_allow() {
    let provider = registry::find("zed").unwrap();
    let config = UsageConfig {
        show_providers: vec![provider.id().into()],
        ..UsageConfig::default()
    };
    let data = published(
        Reading {
            provider,
            report: None,
            error: Some(Error::KeychainAccess.into()),
            access: Some(herdr_usage::Access::Needed),
        },
        &config,
    );
    let (_dir, mut workspace) = app(&data);
    assert!(
        sheet(&workspace)
            .anchor
            .iter()
            .any(|node| has_text(node, "Allow access"))
    );
    open(&mut workspace);
    assert!(nodes(&sheet(&workspace).content).iter().any(|node| {
        matches!(node, Node::Button(button) if button.action == Some(Action::Send {
            to: Some("provider:usage".into()),
            msg: moonframe_providers::from_json(&json!({"allow": "zed"})).unwrap(),
        }))
    }));
}

#[test]
fn long_reports_keep_all_details_inside_a_bounded_scroll_area() {
    let report = Report::new(claude(), Account::default(), vec![Window::new(
        Kind::Weekly,
        40.,
        None,
        None,
    )])
    .with_sections([Section::Facts {
        title: Text::service("Details"),
        facts: (0..30)
            .map(|i| (Text::service(format!("Detail {i}")), Text::service("value")))
            .collect(),
    }]);
    let data = published(
        Reading {
            provider: claude(),
            report: Some(report),
            error: None,
            access: None,
        },
        &UsageConfig::default(),
    );
    let (_dir, mut workspace) = app(&data);
    open(&mut workspace);
    let popover = sheet(&workspace);
    let Node::Stack(viewport) = &*popover.content else {
        panic!("no scroll container");
    };
    assert_eq!(viewport.frame.scroll, Scroll::Y);
    assert!(
        viewport
            .frame
            .max_height
            .is_some_and(|height| height > 0. && height <= 300.)
    );
    let Node::Stack(content) = &viewport.children[0] else {
        panic!("no report content");
    };
    assert!(!content.frame.shrink);
    for i in 0..30 {
        assert!(has_text(&popover.content, &format!("Detail {i}")));
    }
    refresh_is_reachable(popover);
}

/// Two services, one near its limit, as `publish` shapes them.
fn two(codex: &str) -> Value {
    let service = |id: &str, name: &str, used: f64, severity: &str, labels: [&str; 2]| {
        json!({
            "id": id, "name": name, "used": used, "severity": severity, "stale": false,
            "windows": [
                { "title": "5-hour", "label": labels[0], "used": used, "left": 1. - used, "resets_in": "1h 20m" },
                { "title": "Weekly", "label": labels[1], "used": 0.5, "left": 0.5, "resets_in": "2d 3h" },
            ],
            "balances": [], "sections": [],
        })
    };
    let (used, labels) = if codex == "normal" {
        (0.51, ["5h 51%", "Week 30%"])
    } else {
        (0.88, ["5h 88%", "Week 61%"])
    };
    json!({
        "host": "local", "busy": false, "age": 0,
        "providers": [
            service("claude", "Claude", 0.42, "normal", ["5h 42%", "Week 18%"]),
            service("codex", "Codex", used, codex, labels),
        ],
        "headline": ["codex", "claude"],
    })
}

/// Whether the status line says `expected`, the first widget (under the
/// sheet's popover) included.
fn line_says(workspace: &Workspace, expected: &str) -> bool {
    let view = workspace.slot("usage").unwrap().view().unwrap();
    has_text(view, expected)
        || sheet(workspace)
            .anchor
            .iter()
            .any(|node| has_text(node, expected))
}

fn pick(workspace: &mut Workspace, look: &str) {
    workspace.send("usage", "usage", Data::map([("look", look.into())]));
    assert!(
        workspace.problems().is_empty(),
        "{:?}",
        workspace.problems()
    );
}

#[test]
fn each_look_shows_the_services_it_promises() {
    let (_dir, mut workspace) = app(&two("warning"));
    assert!(line_says(&workspace, "5h 42% · Week 18%"));
    assert!(line_says(&workspace, "5h 88% · Week 61%"));

    pick(&mut workspace, "tightest");
    assert!(line_says(&workspace, "88%"));
    assert!(!line_says(&workspace, "Claude"));

    pick(&mut workspace, "pills");
    assert!(line_says(&workspace, "42%"));
    assert!(line_says(&workspace, "88%"));

    pick(&mut workspace, "quiet");
    assert!(line_says(&workspace, "Codex 88% · resets 1h 20m"));
    assert!(!line_says(&workspace, "Claude"));

    // A look it does not know changes nothing.
    pick(&mut workspace, "loud");
    assert!(line_says(&workspace, "Codex 88% · resets 1h 20m"));
}

#[test]
fn quiet_shows_only_its_mark_while_every_service_is_fine_and_still_opens() {
    let (_dir, mut workspace) = app(&two("normal"));
    pick(&mut workspace, "quiet");
    assert!(!line_says(&workspace, "Codex"));
    assert!(!line_says(&workspace, "Claude"));
    open(&mut workspace);
    refresh_is_reachable(sheet(&workspace));
}

#[test]
fn the_compact_looks_name_the_nearest_window_and_keep_it_beside_a_balance() {
    // The weekly window is the nearer, though the session comes first, and
    // the service has a balance too.
    let codex = json!({
        "id": "codex", "name": "Codex", "used": 0.88, "severity": "warning", "stale": false,
        "windows": [
            { "title": "5-hour", "label": "5h 30%", "used": 0.3, "left": 0.7, "resets_in": "1h 20m" },
            { "title": "Weekly", "label": "Week 88%", "used": 0.88, "left": 0.12, "resets_in": "2d 3h" },
        ],
        "balances": [{ "label": "Credits", "text": "$12.00" }],
        "sections": [],
    });
    let data = json!({
        "host": "local", "busy": false, "age": 0,
        "providers": [codex], "headline": ["codex"],
    });
    let (_dir, mut workspace) = app(&data);
    pick(&mut workspace, "quiet");
    assert!(line_says(&workspace, "Codex 88% · resets 2d 3h"));
    pick(&mut workspace, "pills");
    assert!(line_says(&workspace, "88%"));
    assert!(!line_says(&workspace, "Credits: $12.00"));
    pick(&mut workspace, "tightest");
    assert!(line_says(&workspace, "88%"));
}

/// The words of the line's widest versions, as drawn with room to spare.
fn widest(workspace: &Workspace) -> String {
    workspace
        .drawn_text(&moonframe_core::TextOf::Region("status".to_owned()))
        .unwrap_or_default()
}

#[test]
fn a_right_click_holds_every_service_to_a_size() {
    let (_dir, mut workspace) = app(&two("warning"));
    let menu = |workspace: &Workspace| {
        nodes(workspace.slot("usage").unwrap().view().unwrap())
            .into_iter()
            .filter(|node| matches!(node, Node::Popover(_)))
            .count()
    };
    assert_eq!(menu(&workspace), 2);
    workspace.send("usage", "usage", Data::from("size-menu"));
    assert!(widest(&workspace).contains("Usage size"));

    let size = |workspace: &mut Workspace, size: &str| {
        workspace.send("usage", "usage", Data::map([("size", size.into())]));
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        widest(workspace)
    };
    // Each says its limit nearest to full, whatever its place in the list.
    let medium = size(&mut workspace, "medium");
    assert!(!medium.contains("Usage size"), "{medium}");
    assert!(
        medium.contains("5h 88%") && medium.contains("Week 18%") && !medium.contains(" · "),
        "{medium}"
    );
    let tiny = size(&mut workspace, "tiny");
    assert!(tiny.contains("88%") && !tiny.contains("5h"), "{tiny}");
    workspace.reload();
    assert_eq!(widest(&workspace), tiny);
    let auto = size(&mut workspace, "auto");
    assert!(auto.contains("5h 88% · Week 61%"), "{auto}");

    // The other looks have one size, and no menu.
    pick(&mut workspace, "pills");
    assert_eq!(menu(&workspace), 1);
}
