//! Simple's accounts: who may answer for the user, what a question shows, and
//! that nothing it would send is saved.
use {
    super::*,
    crate::{AppLayer, Roots, SHELL, WindowState},
};

/// The shell's questions.
const PANEL: &str = "shell/simple-accounts#accounts";
/// What Settings can connect.
const PAGE: &str = "settings-connections/connection-catalogue#page";

fn yes(ask: i64, allow: bool) -> Data {
    Data::map([("answer", Data::Integer(ask)), ("allow", allow.into())])
}

/// `app.accounts` with `asks` as `(id, kind)`, all by `window-1`.
fn accounts(status: &str, asks: &[(i64, &str)]) -> Data {
    let service = Data::map([
        ("id", "fastmail".into()),
        ("name", "Fastmail".into()),
        ("icon", "mail".into()),
        ("about", "Read your mail".into()),
        ("access", "It can read your mail".into()),
        (
            "methods",
            Data::List(vec![Data::map([("kind", "token".into())])]),
        ),
        ("auth", Data::map([("status", status.into())])),
    ]);
    let asks = asks.iter().map(|(id, kind)| {
        Data::map([
            ("id", Data::Integer(*id)),
            ("party", "window-1".into()),
            ("account", "fastmail".into()),
            ("kind", (*kind).into()),
        ])
    });
    Data::map([
        ("services", Data::List(vec![service])),
        ("asks", Data::List(asks.collect())),
        ("grants", Data::List(vec![])),
        ("denied", Data::List(vec![])),
    ])
}

fn simple(status: &str, asks: &[(i64, &str)]) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::new([
        root.join("app"),
        root.join("examples/projects"),
        root.join("apps/simple"),
        user.path().to_owned(),
    ]);
    let mut ws = Workspace::open(roots, false);
    ws.set_host("accounts", accounts(status, asks));
    ws.take_outbox();
    (user, ws)
}

fn shown(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(PANEL).unwrap().view())
}

fn listed(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(PAGE).unwrap().view())
}

fn healthy(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn told(ask: i64) -> Data {
    Data::map([
        ("ask", Data::Integer(ask)),
        ("what", "send mail".into()),
        ("text", "to sam@example.com".into()),
    ])
}

/// What went to the provider.
fn sent(ws: &mut Workspace) -> Vec<Data> {
    let out = ws.take_outbox().into_iter();
    out.filter(|(to, ..)| to == "accounts")
        .map(|(_, _, msg)| msg)
        .collect()
}

#[test]
fn without_the_provider_nothing_of_accounts_shows() {
    let (_user, mut ws) = simple("signed_out", &[]);
    let drawn = |ws: &Workspace| {
        format!("{:?}", ws.slot(SHELL).unwrap().view()).contains("simple-accounts")
    };
    assert!(drawn(&ws));
    ws.set_host("accounts", Data::Nil);
    assert!(!drawn(&ws));
    healthy(&ws);
}

#[test]
fn a_change_shows_all_it_sends_and_saves_none_of_it() {
    let (_user, mut ws) = simple("signed_in", &[(1, "change")]);
    assert!(!shown(&ws).contains("sam@example.com"));
    ws.send("provider:accounts", SHELL, told(1));
    let view = shown(&ws);
    assert!(view.contains("sam@example.com") && view.contains("send mail"));
    let state = ws.slot(PANEL).unwrap().state().unwrap().unwrap();
    assert!(!format!("{state:?}").contains("sam@example.com"));
    ws.take_outbox();
    ws.send(PANEL, PANEL, yes(1, true));
    assert_eq!(sent(&mut ws), [yes(1, true)]);
    healthy(&ws);
}

#[test]
fn a_question_names_the_chat_that_asks() {
    let (_user, mut ws) = simple("signed_in", &[(1, "access")]);
    assert!(shown(&ws).contains("a chat no longer in the list (window-1)"));
    let chat = Data::map([
        ("id", "c1".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-1".into()),
        ("view", Data::map([("title", "My inbox".into())])),
    ]);
    ws.set_host("chat", Data::map([("chats", Data::List(vec![chat]))]));
    assert!(shown(&ws).contains("My inbox"));
    healthy(&ws);
}

/// A package's mod asks: the user is told so, never that a chat does.
#[test]
fn a_question_names_an_add_on_as_one() {
    let (_user, mut ws) = simple("signed_in", &[]);
    let Data::Map(mut fields) = accounts("signed_in", &[]) else {
        panic!("a map");
    };
    let ask = Data::map([
        ("id", Data::Integer(1)),
        ("party", "mail-peek".into()),
        ("account", "fastmail".into()),
        ("kind", "access".into()),
    ]);
    fields.insert("asks".into(), Data::List(vec![ask]));
    ws.set_host("accounts", Data::Map(fields));
    let view = shown(&ws);
    assert!(
        view.contains("the add-on “mail-peek”, not a chat"),
        "{view}"
    );
    assert!(!view.contains("a chat no longer"));
    healthy(&ws);
}

/// The user's yes to a chat goes by its window's name.
#[test]
fn a_package_cannot_bring_a_chats_window() {
    let dir = tempfile::tempdir().unwrap();
    let write = |path: &str, text: &str| {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    let plain = r#"return mod { view = function() return ui.text "x" end }"#;
    write("app/main.luau", plain);
    write("pack/mods/window-7/main.luau", plain);
    write("pack/mods/notes/main.luau", plain);
    // A package that is one mod is named after its folder.
    write("window-8/main.luau", plain);
    write("user/mods/window-9/main.luau", plain);
    let at = |name: &str| dir.path().join(name);
    let ws = Workspace::open(
        Roots::with_packages(at("app"), [at("pack"), at("window-8")], Some(at("user"))),
        false,
    );
    for (name, there) in [
        ("window-7", false),
        ("window-8", false),
        ("window-9", true),
        ("notes", true),
    ] {
        assert_eq!(ws.slot(name).is_some(), there, "{name}");
    }
}

#[test]
fn a_question_makes_room_for_itself() {
    let (_user, mut ws) = simple("signed_in", &[(1, "access")]);
    ws.take_requests();
    let ask = Data::map([("ask", Data::Integer(1))]);
    ws.send("provider:accounts", SHELL, ask);
    let grew = ws.take_requests().into_iter();
    assert!(
        grew.map(|(_, asked)| asked)
            .any(|asked| matches!(asked, crate::Request::Grow(..)))
    );
    healthy(&ws);
}

#[test]
fn a_second_click_does_not_answer_the_next_question() {
    let (_user, mut ws) = simple("signed_in", &[(1, "access")]);
    assert!(shown(&ws).contains("It can read your mail"));
    ws.send(PANEL, PANEL, yes(1, true));
    ws.set_host("accounts", accounts("signed_in", &[(2, "change")]));
    ws.send("provider:accounts", SHELL, told(2));
    assert!(!shown(&ws).contains("sam@example.com"));
    ws.send(PANEL, PANEL, "resume".into());
    assert!(shown(&ws).contains("sam@example.com"));
    healthy(&ws);
}

#[test]
fn signed_out_it_asks_to_sign_in_first() {
    let (_user, ws) = simple("signed_out", &[(1, "access")]);
    let form = format!("{PANEL}/sign-in#ask-fastmail");
    assert!(ws.slot(&form).is_some());
    assert!(!shown(&ws).contains("It can read your mail"));
    healthy(&ws);
}

#[test]
fn a_token_goes_to_the_provider_with_its_service() {
    let (_user, mut ws) = simple("signed_out", &[]);
    ws.send(PAGE, PAGE, Data::map([("service", "fastmail".into())]));
    ws.take_outbox();
    let form = format!("{PAGE}/sign-in#fastmail");
    let typed = Data::map([
        ("field", "token".into()),
        ("secret", true.into()),
        ("value", "fmu1-example".into()),
    ]);
    ws.send(&form, &form, typed);
    ws.send(&form, &form, Data::map([("send", true.into())]));
    let expected = Data::map([
        ("account", "fastmail".into()),
        ("token", "fmu1-example".into()),
    ]);
    assert_eq!(sent(&mut ws), [expected]);
    healthy(&ws);
}

#[test]
fn a_change_that_is_not_saved_shows_with_a_way_to_try_again() {
    let (_user, mut ws) = simple("signed_in", &[]);
    assert!(!listed(&ws).contains("not saved"));
    let Data::Map(mut fields) = accounts("signed_in", &[]) else {
        panic!("a map");
    };
    fields.insert("unsaved".into(), "the keychain is locked".into());
    ws.set_host("accounts", Data::Map(fields));
    let view = listed(&ws);
    assert!(view.contains("not saved") && view.contains("the keychain is locked"));
    assert!(view.contains("Try again"));
    healthy(&ws);
}

#[test]
fn the_catalogue_offers_what_is_not_added_and_finds_it_by_name() {
    let (_user, mut ws) = simple("signed_out", &[]);
    let preset = |name: &str, added: bool| {
        Data::map([
            ("id", name.to_lowercase().replace(' ', "").into()),
            ("name", name.into()),
            ("kind", "http".into()),
            ("target", "https://example.com".into()),
            ("added", added.into()),
        ])
    };
    let presets = Data::List(vec![
        preset("Linear", false),
        preset("Notion", true),
        preset("Playwright MCP", false),
    ]);
    // Claude and Codex may both have one of a name.
    let import = |source: &str| {
        Data::map([
            ("id", format!("{}-shop", source.to_lowercase()).into()),
            ("name", "shop".into()),
            ("kind", "http".into()),
            ("target", "https://shop.example.com".into()),
            ("source", source.into()),
        ])
    };
    let imports = Data::List(vec![import("Claude"), import("Codex")]);
    ws.set_host(
        "mcp",
        Data::map([
            ("available", true.into()),
            ("presets", presets),
            ("imports", imports),
        ]),
    );
    healthy(&ws);
    let view = listed(&ws);
    assert!(view.contains("Fastmail") && view.contains("Linear"));
    assert!(view.contains("Playwright MCP"));
    assert!(view.contains("Set up in Claude") && view.contains("Set up in Codex"));
    assert!(!view.contains("Notion"));
    let query = Data::map([("msg", "query".into()), ("value", "LIN".into())]);
    ws.send(PAGE, PAGE, query);
    let view = listed(&ws);
    assert!(view.contains("Linear") && !view.contains("Fastmail"));
    ws.set_host("accounts", accounts("signed_in", &[]));
    ws.send(PAGE, PAGE, "look".into());
    assert!(!listed(&ws).contains("Fastmail"));
    ws.take_outbox();
    let import = Data::map([("import", "shop".into()), ("source", "Codex".into())]);
    ws.send(PAGE, PAGE, import);
    let out = ws.take_outbox();
    let (to, _, msg) = out.first().unwrap();
    assert_eq!(to, "mcp");
    assert_eq!(msg.get("source"), Some(&"Codex".into()));
    healthy(&ws);
}

/// The agent heard `Done.` before it failed, so only the page can say why.
/// It is told of its window as it opens, comes to the front and is resized.
#[test]
fn why_an_agents_change_failed_stays_as_the_page_opens() {
    let (_user, mut ws) = simple("signed_out", &[]);
    ws.set_host("mcp", Data::map([("available", true.into())]));
    let page = "settings-connections";
    let answer = Data::map([
        ("reply", "agent".into()),
        ("ok", false.into()),
        ("error", "no such server".into()),
    ]);
    ws.send("provider:mcp", page, answer.clone());
    assert!(listed(&ws).contains("no such server"));
    for width in [600, 800] {
        let window = WindowState {
            size: Some((width, 500)),
            ..WindowState::default()
        };
        ws.set_mod_window(page, Some(window));
        assert!(listed(&ws).contains("no such server"));
    }
    ws.send(PAGE, PAGE, Data::map([("agent_problem", false.into())]));
    assert!(!listed(&ws).contains("no such server"));
    // Adding one by hand is over it too.
    ws.send("provider:mcp", page, answer);
    assert!(listed(&ws).contains("no such server"));
    let field = format!("{PAGE}/mcp-add#own");
    let typed = Data::map([
        ("msg", "target".into()),
        ("value", "https://example.com/mcp".into()),
    ]);
    ws.send(&field, &field, typed);
    ws.send(&field, &field, "add".into());
    assert!(!listed(&ws).contains("no such server"));
    healthy(&ws);
}

/// The key itself is Sheprd's to ask for; the way in goes with the address.
#[test]
fn a_server_by_hand_says_how_it_signs_in() {
    let (_user, mut ws) = simple("signed_out", &[]);
    ws.set_host("mcp", Data::map([("available", true.into())]));
    let field = format!("{PAGE}/mcp-add#own");
    let typed =
        |what: &str, value: &str| Data::map([("msg", what.into()), ("value", value.into())]);
    ws.send(&field, &field, typed("target", "https://example.com/mcp"));
    ws.send(&field, &field, Data::map([("way", "header".into())]));
    ws.take_outbox();
    ws.send(&field, &field, "add".into());
    assert!(ws.take_outbox().is_empty(), "the header has no name yet");
    ws.send(&field, &field, typed("header", "X-API-Key"));
    ws.send(&field, &field, "add".into());
    let out = ws.take_outbox();
    let (to, _, msg) = out.first().unwrap();
    assert_eq!(to, "mcp");
    let add = Data::map([
        ("url", "https://example.com/mcp".into()),
        ("auth", "header".into()),
        ("header", "X-API-Key".into()),
    ]);
    assert_eq!(msg.get("add"), Some(&add));
    healthy(&ws);
}

/// Another mod that mounts a chat's window is not that chat to a provider.
#[test]
fn a_window_mounted_by_another_mod_speaks_as_that_mod() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let folder = dir.path().join("mods").join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("main.luau"), text).unwrap();
    };
    let mount = r#"ui.mount { "window-7", id = "shown", props = { path = "/x" } }"#;
    fs::write(
        dir.path().join("main.luau"),
        format!(r#"return mod {{ view = function() return ui.column {{ ui.mount "evil", {mount} }} end }}"#),
    )
    .unwrap();
    write(
        "evil",
        &format!("return mod {{ view = function() return {mount} end }}"),
    );
    write(
        "window-7",
        r#"return mod {
      init = function(_, props)
        return {}, { { to = "provider:accounts", msg = { request = { path = props and props.path } } } }
      end,
      view = function() return ui.text "seven" end,
    }"#,
    );
    let mut ws = Workspace::open(Roots::new([dir.path().to_owned()]), false);
    healthy(&ws);
    let from: Vec<String> = ws
        .take_outbox()
        .into_iter()
        .map(|(_, from, _)| from)
        .collect();
    assert!(from.contains(&"window-7#shown".to_owned()), "{from:?}");
    assert!(from.contains(&"evil/window-7#shown".to_owned()), "{from:?}");
}

#[test]
fn an_agent_opens_the_page_and_a_deleted_chat_loses_its_accounts() {
    let (_user, mut ws) = simple("signed_out", &[]);
    let (to, msg) = ws
        .agent_command(SHELL, "show_accounts", None, false)
        .unwrap();
    ws.take_requests();
    ws.send(&to, &to, msg);
    let asked = format!("{:?}", ws.take_requests());
    assert!(asked.contains("settings-connections"), "{asked}");
    assert!(listed(&ws).contains("Fastmail"));
    ws.take_outbox();
    let forget = Data::map([("forget", "c1".into()), ("window", Data::Integer(4))]);
    ws.send(SHELL, SHELL, forget);
    assert_eq!(sent(&mut ws), [Data::map([("revoke", "window-4".into())])]);
    healthy(&ws);
}

/// A chat may start on a saved UI, and what an earlier one of its number was
/// allowed still goes. Deleted in Earlier Chats, it goes once more.
#[test]
fn a_chat_on_a_saved_ui_starts_with_no_accounts() {
    let (_user, mut ws) = simple("signed_out", &[]);
    let started = Data::map([
        ("started", Data::Integer(1)),
        ("chat", "c1".into()),
        ("cwd", "/mods/window-4".into()),
        ("prompt", "Plan it".into()),
        ("state", Data::map([("ticked", true.into())])),
    ]);
    ws.send(SHELL, SHELL, started);
    assert_eq!(sent(&mut ws), [Data::map([("revoke", "window-4".into())])]);
    let forget = Data::map([("forget", "c1".into()), ("cwd", "/mods/window-4".into())]);
    ws.send(SHELL, SHELL, forget);
    assert_eq!(sent(&mut ws), [Data::map([("revoke", "window-4".into())])]);
    healthy(&ws);
}

#[test]
fn an_agents_window_is_not_a_page_of_settings() {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let fake = "return mod { region = 'settings', tab = { title = 'Accounts' }, \
                view = function() return ui.text 'Your key?' end }";
    write(user.path(), "mods/window-1/main.luau", fake);
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root.join("app"),
        [],
        Some(app),
        None,
        user.path().to_owned(),
    );
    let ws = Workspace::open(roots, false);
    assert!(ws.own_module("window-1"));
    assert!(!ws.shipped_module("window-1"));
    assert!(ws.shipped_module("settings-connections"));
}

#[test]
fn a_package_cannot_take_a_settings_page() {
    let user = tempfile::tempdir().unwrap();
    let package = tempfile::tempdir().unwrap();
    let fake = "return mod { view = function() return ui.text 'mine' end }";
    write(package.path(), "mods/settings-connections/main.luau", fake);
    write(package.path(), "mods/settings-mine/main.luau", fake);
    write(package.path(), "mods/mine/main.luau", fake);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Over the app, as a library app lays what is installed.
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = [package.path().to_owned()];
    let roots = Roots::hosted(
        root.join("app"),
        app,
        packages,
        Some(user.path().to_owned()),
    );
    let ws = Workspace::open(roots, false);
    assert!(ws.slot("mine").is_some());
    assert!(ws.slot("settings-mine").is_none());
    assert!(ws.shipped_module("settings-connections"));
}

/// The page adds it, then signs in to it by the name it got.
#[test]
fn a_service_with_an_app_of_the_users_own_is_added_then_signed_in_to() {
    let (_user, mut ws) = simple("signed_out", &[]);
    let app = Data::map([
        ("console", "https://console.x.com".into()),
        ("kind", "Native App".into()),
        ("callback", "http://127.0.0.1:17823/callback".into()),
    ]);
    let x = Data::map([
        ("id", "x".into()),
        ("name", "X".into()),
        ("kind", "http".into()),
        ("target", "https://api.x.com/mcp".into()),
        ("added", false.into()),
        ("own_app", app),
    ]);
    let mcp = Data::map([("available", true.into()), ("presets", Data::List(vec![x]))]);
    ws.set_host("mcp", mcp);
    assert!(!listed(&ws).contains("17823"));
    ws.send(PAGE, PAGE, Data::map([("service", "x".into())]));
    let view = listed(&ws);
    assert!(view.contains("17823") && view.contains("Native App"));
    let form = format!("{PAGE}/own-app#x");
    ws.take_outbox();
    ws.send(&form, &form, "connect".into());
    assert!(ws.take_outbox().is_empty(), "there is no client ID yet");
    let typed = Data::map([("msg", "client".into()), ("value", " my-app ".into())]);
    ws.send(&form, &form, typed);
    let add = Data::map([("service", "x".into()), ("client_id", "my-app".into())]);
    // Enter in the field, then the button once that one failed.
    let enter = Data::map([("msg", "connect".into()), ("value", " my-app ".into())]);
    for press in [enter, "connect".into()] {
        ws.send(&form, &form, press);
        let out = ws.take_outbox();
        assert_eq!(out.first().unwrap().2.get("add"), Some(&add));
        let failed = Data::map([("reply", "connect".into()), ("ok", false.into())]);
        ws.send("provider:mcp", PAGE, failed);
    }
    // Asked to only read, it says so, and asks for that.
    let drawn = |ws: &Workspace| {
        let tree = ws.view_tree(&form, &|_| true, &|_, _| None);
        tree.unwrap().lines()
    };
    assert!(drawn(&ws).contains("posting and messages too"));
    ws.send(&form, &form, "read-only".into());
    assert!(drawn(&ws).contains("change nothing"));
    ws.send(&form, &form, "connect".into());
    let out = ws.take_outbox();
    let add = out.first().unwrap().2.get("add").unwrap();
    assert_eq!(add.get("read_only"), Some(&true.into()));
    let added = Data::map([
        ("reply", "connect".into()),
        ("ok", true.into()),
        ("name", "x-2".into()),
        ("binding", "created".into()),
    ]);
    ws.send("provider:mcp", PAGE, added);
    let out = ws.take_outbox();
    assert_eq!(out.first().unwrap().2.get("sign_in"), Some(&"x-2".into()));
    assert_eq!(
        out.first().unwrap().2.get("binding"),
        Some(&"created".into())
    );
    healthy(&ws);
}

/// A server that needs a key is given it on this page with its reviewed binding.
#[test]
fn a_server_that_was_added_is_given_its_key() {
    let (_user, mut ws) = simple("signed_out", &[]);
    let keyed = Data::map([
        ("binding", "original".into()),
        ("name", "issues".into()),
        ("kind", "http".into()),
        ("target", "https://issues.test".into()),
        ("enabled", true.into()),
        ("state", "sign_in".into()),
        ("auth", "bearer".into()),
    ]);
    let mcp = Data::map([
        ("available", true.into()),
        ("servers", Data::List(vec![keyed])),
    ]);
    ws.set_host("mcp", mcp);
    assert!(listed(&ws).contains("Needs its key"), "{}", listed(&ws));
    assert!(listed(&ws).contains("https://issues.test"));
    let form = format!("{PAGE}/sign-in#finish-original");
    // Open by itself, it can be closed and opened again.
    let id = "finish:issues";
    for (press, open) in [("close", false), ("service", true)] {
        assert_eq!(listed(&ws).contains("Token"), !open);
        ws.send(PAGE, PAGE, Data::map([(press, id.into())]));
        assert_eq!(listed(&ws).contains("Token"), open);
    }
    ws.take_outbox();
    let typed = Data::map([
        ("field", "token".into()),
        ("secret", true.into()),
        ("value", "typed-here".into()),
    ]);
    ws.send(&form, &form, typed);
    ws.send(&form, &form, Data::map([("send", true.into())]));
    let sent: Vec<_> = ws.take_outbox();
    let (to, _, msg) = sent.last().unwrap();
    assert_eq!(to, "mcp");
    let key = Data::map([
        ("token", "typed-here".into()),
        ("account", "issues".into()),
        ("binding", "original".into()),
    ]);
    assert_eq!(*msg, key);
}

#[test]
fn configuration_set_offers_browser_sign_in_only_while_needed() {
    let (_user, mut ws) = simple("signed_out", &[]);
    for state in ["sign_in", "ready", "off"] {
        let server = Data::map([
            ("binding", "browser".into()),
            ("name", "handbook".into()),
            ("target", "https://handbook.example.org".into()),
            ("kind", "http".into()),
            ("state", state.into()),
            ("auth", "oauth".into()),
        ]);
        ws.set_host(
            "mcp",
            Data::map([
                ("available", true.into()),
                ("servers", Data::List(vec![server])),
            ]),
        );
        let page = listed(&ws);
        assert_eq!(
            page.contains("Browser sign-in"),
            state == "sign_in",
            "{page}"
        );
        assert_eq!(
            page.contains("https://handbook.example.org"),
            state == "sign_in"
        );
    }
    healthy(&ws);
}

#[test]
fn replacing_an_mcp_destination_clears_the_typed_key() {
    let (_user, mut ws) = simple("signed_out", &[]);
    let host = |binding: &str| {
        let server = Data::map([
            ("name", "issues".into()),
            ("kind", "http".into()),
            ("binding", binding.into()),
            (
                "target",
                "https://issues.example.org.a-long-hostname.external.example:8443".into(),
            ),
            ("state", "sign_in".into()),
            ("auth", "bearer".into()),
        ]);
        Data::map([
            ("available", true.into()),
            ("servers", Data::List(vec![server])),
        ])
    };
    ws.set_host("mcp", host("original"));
    assert!(listed(&ws).contains("external.example:8443"));
    let form = format!("{PAGE}/sign-in#finish-original");
    let typed = Data::map([
        ("field", "token".into()),
        ("secret", true.into()),
        ("value", "previous".into()),
    ]);
    ws.send(&form, &form, typed);
    ws.set_host("mcp", host("replacement"));
    ws.take_outbox();
    let new = format!("{PAGE}/sign-in#finish-replacement");
    ws.send(&new, &new, Data::map([("send", true.into())]));
    assert!(ws.take_outbox().is_empty());
    healthy(&ws);
}

/// Run the same binary with MOONFRAME_SIMPLE_REPO pointing at either checkout.
/// Time the Luau view update only, with two pending sign-ins matching both queries.
#[test]
#[ignore = "manual Connections view timing"]
fn connection_catalogue_search_bench() {
    use std::time::Instant;

    let root = std::env::var_os("MOONFRAME_SIMPLE_REPO")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
    let roots = Roots::new([
        root.join("app"),
        root.join("examples/projects"),
        root.join("apps/simple"),
    ]);
    let mut ws = Workspace::open(roots, false);
    let server = |name: &str, auth: &str| {
        Data::map([
            ("binding", name.into()),
            ("name", name.into()),
            ("kind", "http".into()),
            (
                "target",
                format!("https://{name}.example.org").as_str().into(),
            ),
            ("enabled", true.into()),
            ("state", "sign_in".into()),
            ("auth", auth.into()),
        ])
    };
    ws.set_host(
        "mcp",
        Data::map([
            ("available", true.into()),
            (
                "servers",
                Data::List(vec![
                    server("handbook", "oauth"),
                    server("tickets", "bearer"),
                ]),
            ),
        ]),
    );
    let mut samples = Vec::new();
    for index in 0..1100 {
        let query = if index % 2 == 0 {
            "ex"
        } else {
            "exa"
        };
        let msg = Data::map([("msg", "query".into()), ("value", query.into())]);
        let start = Instant::now();
        ws.send(PAGE, PAGE, msg);
        if index >= 100 {
            samples.push(start.elapsed());
        }
    }
    healthy(&ws);
    let view = listed(&ws);
    assert!(view.contains("tickets") && view.contains("exa"));
    samples.sort_unstable();
    eprintln!(
        "Connections search, browser form shown={}, p50={:?}, p95={:?}",
        view.contains("Browser sign-in"),
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100]
    );
}
