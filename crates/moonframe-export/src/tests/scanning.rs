use super::*;

fn found(files: &[(&str, &str)]) -> Vec<(String, usize, String)> {
    let desk = Desk::new();
    for (path, text) in files {
        desk.write(&format!("window/{path}"), text);
    }
    scan(&desk.path("window"), &desk.kit())
        .into_iter()
        .map(|problem| {
            assert!(!problem.fix.is_empty());
            (
                problem.file,
                problem.line.unwrap_or_default(),
                problem.message,
            )
        })
        .collect()
}

/// A window whose source starts with `source`, its first line.
fn window(source: &str) -> Vec<(String, usize, String)> {
    found(&[("main.luau", &format!("{source}\n{MAIN}"))])
}

#[test]
fn a_window_of_local_and_approved_components_is_fine() {
    let main = format!(
        "local board = use 'board'\nlocal row: any = use(\"row\") {{}}\nlocal msg = {{ use = name }}\nmsg.use = 1\n{MAIN}"
    );
    let row = "local cell = use \"cell\"\nlocal cells = use [[cell]]\nreturn component {}";
    assert_eq!(
        found(&[
            ("main.luau", &main),
            ("components/row.luau", row),
            (
                "components/cell.luau",
                "-- use 'nothing'\nreturn component {}"
            ),
        ]),
        []
    );
}

#[test]
fn a_component_that_is_missing_or_computed_says_where() {
    let missing = window("\nlocal a = use 'nowhere'");
    assert!(
        matches!(missing.as_slice(), [(file, 2, says)] if file == "main.luau" && says.contains("`nowhere`"))
    );
    for computed in ["use(name)", "use('a' .. b)", "use `a{b}`", "local u = use"] {
        let found = window(computed);
        assert!(
            matches!(found.as_slice(), [(_, 1, says)] if says.contains("by code")),
            "{computed}: {found:?}"
        );
    }
    // Also in a component that nothing uses, as it is packed with the rest.
    let unused = found(&[("components/old.luau", "use 'gone'")]);
    assert!(matches!(unused.as_slice(), [(file, 1, _)] if file == "components/old.luau"));
}

#[test]
fn a_cycle_is_told_once() {
    let cycle = found(&[
        ("main.luau", &format!("use 'a'\n{MAIN}")),
        ("components/a.luau", "use 'b'"),
        ("components/b.luau", "\nuse 'a'"),
    ]);
    assert!(
        matches!(cycle.as_slice(), [(file, 2, says)] if file == "components/b.luau" && says.contains("`a` uses itself"))
    );
    // `board` of the kit takes the window's own `records`, which takes it back.
    let through = found(&[("components/records.luau", "use 'board'")]);
    assert!(
        matches!(through.as_slice(), [(file, 1, _)] if file == "components/records.luau"),
        "{through:?}"
    );
}

#[test]
fn what_needs_another_program_or_the_network_is_refused() {
    for (source, says) in [
        ("local a = ui.video { url = '' }", "`ui.video`"),
        ("local a = ui['web_view'] {}", "`ui.web_view`"),
        ("local a = ui.map {}", "`ui.map`"),
        (
            "local a = { to = 'provider:chat', msg = 1 }",
            "`provider:chat`",
        ),
        ("local a = send 'app:window' {}", "`app:window`"),
        (
            "local a = { view = function(state, app) return app.chat end }",
            "`app.chat`",
        ),
        (
            "local a = { build = function(props: any, state: any, app: any): Element return app['mail'] end }",
            "`app.mail`",
        ),
    ] {
        let found = window(source);
        assert!(
            matches!(found.as_slice(), [(_, 1, message)] if message.contains(says)),
            "{source}: {found:?}"
        );
    }
    for fine in [
        "local a = ui.row { ui.text 'app: open', 'provider: none' }",
        "local a = thing.ui.video",
        "local a = { view = function(state, app) return app.window.width, app.dark end }",
        // Another `app`, which is the window's own.
        "for _, app in apps do print(app.name) end",
        "for app in apps do print(app.name) end",
        "local app = {} print(app.name)",
        "local function row(app) return app.name end",
        "local row = function(app) return app.name end",
        "local function row(state, app) return app.name end",
        "local a = { view = function(app) return app.name end }",
        "print(app.name)",
    ] {
        assert_eq!(window(fine), [], "{fine}");
    }
}

#[test]
fn a_provider_a_layout_and_a_broken_file_are_refused() {
    let provider = found(&[("provider/provider.toml", "")]);
    assert!(matches!(provider.as_slice(), [(file, ..)] if file == "provider"));
    let tabs = found(&[(
        "main.luau",
        "return mod { tab = { props = { window = false } }, view = 1 }",
    )]);
    assert!(matches!(tabs.as_slice(), [(_, 1, says)] if says.contains("hides")));
    let broken = found(&[("main.luau", "local a = \"")]);
    assert!(matches!(broken.as_slice(), [(_, 1, says)] if says.contains("never ends")));
    let large = found(&[("components/big.luau", &" ".repeat((1 << 20) + 1))]);
    assert!(matches!(large.as_slice(), [(_, _, says)] if says.contains("larger")));
}

#[cfg(unix)]
#[test]
fn a_linked_file_is_refused() {
    let desk = Desk::new();
    std::os::unix::fs::symlink(desk.path("kit/LICENSE"), desk.path("window/style.luau")).unwrap();
    let found = scan(&desk.path("window"), &desk.kit());
    assert!(matches!(found.as_slice(), [problem] if problem.file == "style.luau"));
}

#[test]
fn the_refused_elements_are_those_a_sent_window_cannot_draw() {
    let confined = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../moonframe-core/src/node/read/confined.rs"
    );
    let confined = fs::read_to_string(confined).unwrap();
    let refused = confined
        .split("=> Ok(()),")
        .nth(1)
        .and_then(|rest| rest.split("=>").next())
        .unwrap();
    let names = refused
        .split("Element::")
        .skip(1)
        .map(|name| name.split_whitespace().next().unwrap().to_lowercase());
    for name in names {
        assert_eq!(window(&format!("ui.{name} {{}}")).len(), 1, "{name}");
    }
}
