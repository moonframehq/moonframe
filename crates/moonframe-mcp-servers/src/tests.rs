#![allow(clippy::unwrap_used, clippy::expect_used)]

// keep-sorted start
mod imports;
mod permissions;
mod signing;
// keep-sorted end

use {
    crate::{Provider, edit, own, sign_in::SignIns},
    herdr_mcp::{
        client::SHEPRD,
        gateway::{Config, Server},
    },
    moonframe_providers::{Event, Handle, Native, from_json, to_json},
    serde_json::{Value, json},
    std::sync::{Arc, Mutex},
};

struct Harness {
    provider: Provider,
    host: Handle,
    published: Arc<Mutex<Vec<Value>>>,
    sent: Arc<Mutex<Vec<(String, Value)>>>,
    /// The pages the browser was sent to.
    opened: Arc<Mutex<Vec<String>>>,
    _dir: tempfile::TempDir,
}

impl Harness {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let published = Arc::new(Mutex::new(Vec::new()));
        let sent = Arc::new(Mutex::new(Vec::new()));
        let events: moonframe_providers::Events = {
            let (published, sent) = (Arc::clone(&published), Arc::clone(&sent));
            Arc::new(move |event| match event {
                Event::Published { data, .. } => published.lock().unwrap().push(to_json(&data)),
                Event::Sent { to, msg, .. } => sent.lock().unwrap().push((to, to_json(&msg))),
                _ => {},
            })
        };
        let settings = from_json(&json!({ "managers": ["shell"] })).unwrap();
        let host = Handle::new("mcp", dir.path(), settings, events);
        // Never the user's list, nor their browser.
        let config = own::at("test", "Test", dir.path().join("mcp"));
        // Nor their keyring, which a build machine has none of.
        config
            .edit(|settings| {
                settings.allow_plaintext = true;
                Ok(())
            })
            .unwrap();
        let opened = Arc::new(Mutex::new(Vec::new()));
        let signs = SignIns::new({
            let opened = Arc::clone(&opened);
            Arc::new(move |url| {
                opened.lock().unwrap().push(url.to_owned());
                Ok(())
            })
        });
        let mut provider = Provider::new(config, signs);
        provider.start(&host).unwrap();
        let mods = dir.path().join("mods");
        for chat in ["window-1", "window-2"] {
            std::fs::create_dir_all(mods.join(chat)).unwrap();
        }
        provider.mods = Some(mods);
        Self {
            provider,
            host,
            published,
            sent,
            opened,
            _dir: dir,
        }
    }

    fn send(&mut self, from: &str, message: Value) -> Value {
        self.provider
            .receive(&self.host, from, from_json(&message).unwrap());
        self.published.lock().unwrap().last().cloned().unwrap()
    }

    fn answer(&self) -> Value {
        self.sent.lock().unwrap().last().unwrap().1.clone()
    }
}

fn server<'a>(view: &'a Value, name: &str) -> &'a Value {
    view["servers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("no server `{name}` in {view}"))
}

#[test]
fn an_empty_list_is_available_and_offers_the_presets() {
    let harness = Harness::new();
    let view = harness.published.lock().unwrap()[0].clone();
    assert_eq!(view["available"], true);
    assert_eq!(view["active"], 0);
    assert_eq!(view["servers"], json!([]));
    let presets = view["presets"].as_array().unwrap();
    assert!(
        presets
            .iter()
            .any(|p| p["id"] == "linear" && p["kind"] == "http")
    );
    assert!(presets.iter().all(|p| p["added"] == false));
}

#[test]
fn a_preset_is_added_ready_and_marked_added() {
    let mut harness = Harness::new();
    let view = harness.send("shell", json!({ "add": "playwright", "id": 1 }));
    assert_eq!(
        harness.answer(),
        json!({ "reply": 1, "action": "add", "ok": true, "name": "playwright", "binding": server(&view, "playwright")["binding"] })
    );
    let row = server(&view, "playwright");
    assert_eq!(
        (row["kind"].as_str(), row["state"].as_str()),
        (Some("command"), Some("ready"))
    );
    assert_eq!(row["preset"], "playwright");
    assert_eq!(view["active"], 1);
    let preset = view["presets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == "playwright")
        .unwrap();
    assert_eq!(preset["added"], true);
}

#[test]
fn a_server_by_hand_is_named_from_where_it_is_and_kept_unique() {
    let mut harness = Harness::new();
    harness.send(
        "shell",
        json!({ "add": { "url": "https://mcp.example.com/mcp" } }),
    );
    let view = harness.send(
        "shell",
        json!({ "add": { "url": "https://mcp.example.com/other" } }),
    );
    let first = server(&view, "example");
    assert_eq!(first["auth"], "oauth");
    assert_eq!(first["state"], "sign_in");
    assert_eq!(
        server(&view, "example-2")["target"],
        "https://mcp.example.com"
    );

    let view = harness.send(
        "shell",
        json!({ "add": { "name": "files", "command": "/bin/echo", "args": ["a", "b"] } }),
    );
    assert_eq!(server(&view, "files")["target"], "echo");
}

#[test]
fn turning_off_and_removing_change_what_chats_get() {
    let mut harness = Harness::new();
    harness.send("shell", json!({ "add": "playwright" }));
    let view = harness.send("shell", json!({ "disable": "playwright" }));
    assert_eq!(server(&view, "playwright")["state"], "off");
    assert_eq!(view["active"], 0);
    let view = harness.send("shell", json!({ "enable": "playwright" }));
    assert_eq!(view["active"], 1);
    let view = harness.send("shell", json!({ "remove": "playwright" }));
    assert_eq!(view["servers"], json!([]));
}

#[test]
fn only_managers_change_the_list() {
    let mut harness = Harness::new();
    let view = harness.send("window-3", json!({ "add": "playwright", "id": "x" }));
    assert_eq!(view["servers"], json!([]));
    let answer = harness.answer();
    assert_eq!(answer["ok"], false);
    assert!(answer["error"].as_str().unwrap().contains("managers"));
    // A component the shell drew counts as the shell.
    let view = harness.send("shell/mcp-servers#main", json!({ "add": "playwright" }));
    server(&view, "playwright");
}

#[test]
fn bad_requests_are_refused_with_a_reason() {
    let mut harness = Harness::new();
    for add in [
        json!("nope"),
        json!({ "url": "https://a.dev", "command": "/bin/a" }),
        json!(3),
    ] {
        harness.send("shell", json!({ "add": add, "id": 1 }));
        assert_eq!(harness.answer()["ok"], false, "{add}");
    }
    harness.send("shell", json!({ "enable": "missing", "id": 2 }));
    assert_eq!(harness.answer()["ok"], false);
}

#[test]
fn names_come_from_where_a_server_is() {
    let url = |url: &str| Server {
        url: Some(url.to_owned()),
        ..Server::default()
    };
    let command = |command: &str, args: &[&str]| Server {
        command: Some(command.to_owned()),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        ..Server::default()
    };
    assert_eq!(
        edit::suggested_name(&url("https://mcp.linear.app/mcp")),
        "linear"
    );
    assert_eq!(
        edit::suggested_name(&url("http://localhost:3000/mcp")),
        "localhost"
    );
    assert_eq!(
        edit::suggested_name(&command("npx", &[
            "-y",
            "@modelcontextprotocol/server-github@1.0"
        ])),
        "server-github"
    );
    assert_eq!(
        edit::suggested_name(&command("/usr/local/bin/my_tool", &["--x"])),
        "my-tool"
    );
}

#[test]
fn the_list_is_the_app_s_own() {
    let harness = Harness::new();
    let settings = harness.provider.config.read().unwrap();
    assert!(settings.servers.is_empty());
    let sheprd = Config::local().unwrap().path();
    assert_ne!(own::config().path(), sheprd);
    assert_ne!(own::GATEWAY, SHEPRD.gateway);
}

#[test]
fn what_could_be_a_secret_is_never_published() {
    let url = |url: &str| Server {
        url: Some(url.to_owned()),
        ..Server::default()
    };
    let command = |command: &str, args: &[&str]| Server {
        command: Some(command.to_owned()),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        ..Server::default()
    };
    let target = crate::view::target;
    assert_eq!(
        target(&url(
            "https://me:pw@mcp.example.com:8080/mcp/sk-1/sse?key=a#x"
        )),
        "https://mcp.example.com:8080"
    );
    assert_eq!(
        target(&command("npx", &[
            "-y",
            "@playwright/mcp@0.0.87",
            "--headless"
        ])),
        "npx @playwright/mcp@0.0.87"
    );
    assert_eq!(
        target(&command("npx", &[
            "mcp-remote@latest",
            "https://x.dev/sse?token=1"
        ])),
        "npx mcp-remote@latest"
    );
    for args in [
        &["--api-key", "abc"][..],
        &["-e", "GITHUB_TOKEN=ghp_1"],
        &["postgres://me:pw@db.local/app"],
        &["user@secret-host"],
        &["@scope/name@not-a-version"],
        &["-psecret", "sk_live_9"],
        &["--password", "summer@2024"],
        &["summer@2024"],
    ] {
        assert_eq!(
            target(&command("/usr/local/bin/tool", args)),
            "tool",
            "{args:?}"
        );
    }
}

#[test]
fn only_a_runner_s_package_is_shown() {
    let command = |command: &str, args: &[&str]| Server {
        command: Some(command.to_owned()),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        ..Server::default()
    };
    let target = crate::view::target;
    assert_eq!(
        target(&command("pnpm", &["dlx", "@acme/mcp@1.0.0"])),
        "pnpm @acme/mcp@1.0.0"
    );
    assert_eq!(
        target(&command("npx", &["--registry", "@acme/mcp@1.0.0"])),
        "npx"
    );
    assert_eq!(
        target(&command("npx", &["--password", "summer@2024"])),
        "npx"
    );
    assert_eq!(target(&command("/opt/tool", &["@acme/mcp@1.0.0"])), "tool");
    // A variable set by `env`, and a short flag's value, as Greptile found.
    assert_eq!(
        target(&command("env", &[
            "GITHUB_TOKEN=secret",
            "npx",
            "-y",
            "@modelcontextprotocol/server-github"
        ])),
        "env"
    );
    assert_eq!(
        target(&command("npx", &[
            "-H",
            "Authorization: Bearer x",
            "@acme/mcp"
        ])),
        "npx"
    );
}

/// What publishing `app.mcp` costs at Sheprd's most active servers (32) and
/// 200 chats, with and without one switched for some, on the provider's own
/// thread, never a frame's:
/// `cargo test --release -p moonframe-mcp-servers publish_cost -- --ignored --nocapture`
#[test]
#[ignore = "a measurement, not a check"]
fn publish_cost() {
    let mut harness = Harness::new();
    for n in 0..32 {
        harness.send(
            "shell",
            json!({ "add": { "name": format!("s{n}"), "command": "npx", "args": ["-y", format!("@acme/server-{n}@1.0.{n}")] } }),
        );
    }
    let mods = harness.provider.mods.clone().unwrap();
    for n in 3..=200 {
        std::fs::create_dir_all(mods.join(format!("window-{n}"))).unwrap();
    }
    let config = harness.provider.config.clone();
    let runs = 100;
    for switched in [0, 20] {
        for n in 1..=switched {
            let chat = format!("window-{n}");
            harness.send(
                "shell",
                json!({ "switch": "s1", "chat": chat, "on": false }),
            );
        }
        let started = std::time::Instant::now();
        for _ in 0..runs {
            std::hint::black_box(crate::view::view(
                Some(&config),
                &harness.provider.known,
                None,
                Some(&mods),
            ));
        }
        let view = started.elapsed() / runs;
        let started = std::time::Instant::now();
        for _ in 0..runs {
            harness.send("shell", json!({}));
        }
        let publish = started.elapsed() / runs;
        println!(
            "32 servers, 200 chats, {switched} switched: view {view:?}, read + publish {publish:?}"
        );
    }
}

#[test]
fn settings_lists_turns_off_and_removes_a_server() {
    use {
        crate::connected::Servers,
        moonframe_connections::{Act, Service as _, State},
    };
    let mut harness = Harness::new();
    harness.send("shell", json!({ "add": "playwright" }));
    let settings: Servers = harness.provider.servers(&harness.host);
    let one = settings.connections().unwrap().remove(0);
    assert!(one.everyone && one.added());
    assert_eq!((one.state, one.on), (State::Connected, Some(true)));
    settings.act(&one.id, Act::Turn(false)).unwrap();
    assert_eq!(settings.connections().unwrap()[0].on, Some(false));
    // Woken, the provider tells the mods.
    harness.provider.tick(&harness.host);
    let view = harness.published.lock().unwrap().last().cloned().unwrap();
    assert_eq!(server(&view, &one.id)["enabled"], false);
    settings.act(&one.id, Act::Disconnect).unwrap();
    assert!(settings.connections().unwrap().is_empty());
    // Both require the bound form.
    harness.send("shell", json!({ "add": "linear" }));
    let key = json!({ "url": "https://mcp.example.com", "auth": "bearer" });
    harness.send("shell", json!({ "add": key }));
    let one = settings.connections().unwrap().remove(0);
    assert_eq!((one.id.as_str(), one.title.as_str()), ("linear", "Linear"));
    assert!(one.color.is_some());
    let forms: Vec<_> = (settings.connections().unwrap().into_iter())
        .map(|one| (one.id, one.state, one.form))
        .collect();
    assert_eq!(forms, [
        ("linear".to_owned(), State::SignIn, true),
        ("example".to_owned(), State::SignIn, true),
    ]);
    assert!(settings.act("example", Act::SignIn).is_err());
    assert!(settings.act("linear", Act::SignIn).is_err());
}

/// Named by the user, it keeps that name and still looks like Linear.
#[test]
fn a_server_with_a_preset_shows_as_itself() {
    use moonframe_connections::Service as _;
    let mut harness = Harness::new();
    let add = json!({ "add": { "name": "work-issues", "url": "https://mcp.linear.app/mcp" } });
    let view = harness.send("shell", add);
    let linear = (view["presets"].as_array().unwrap().iter())
        .find(|preset| preset["id"] == "linear")
        .unwrap();
    assert!(linear["about"].as_str().unwrap().contains("issues"));
    let settings = harness.provider.servers(&harness.host);
    let one = settings.connections().unwrap().remove(0);
    assert_eq!(one.title, "work-issues");
    assert_eq!(linear["icon"], one.icon.as_str());
}

#[test]
fn a_url_by_hand_says_how_it_signs_in() {
    let mut harness = Harness::new();
    let url = "https://mcp.example.com/mcp";
    let add = json!({ "add": { "url": url, "auth": "header" }, "id": 1 });
    harness.send("shell", add);
    assert_eq!(harness.answer()["ok"], false, "a header needs its name");
    let add = json!({ "add": { "url": url, "auth": "header", "header": "X-API-Key" }, "id": 2 });
    let view = harness.send("shell", add);
    assert_eq!(harness.answer()["ok"], true);
    assert_eq!(server(&view, "example")["auth"], "header");
    let view = harness.send(
        "shell",
        json!({ "add": { "name": "open", "url": "http://127.0.0.1:9/mcp", "auth": "none" } }),
    );
    assert_eq!(server(&view, "open")["state"], "ready");
}

/// By the rules the gateway reads: whether the chat in `window` gets `name`.
fn gets(harness: &Harness, window: &str, name: &str) -> bool {
    let settings = harness.provider.config.read().unwrap();
    let folder = harness.provider.mods.as_ref().unwrap().join(window);
    let record = settings.find(name).unwrap();
    let folder = herdr_mcp::gateway::folder_id(&folder).unwrap();
    settings.policy(record).permits(&folder)
}

#[test]
fn a_server_is_switched_for_one_chat_and_forgotten_with_it() {
    let mut harness = Harness::new();
    let view = harness.send("shell", json!({ "add": "playwright" }));
    assert_eq!(view["chats"], json!({}));
    let off = json!({ "switch": "playwright", "chat": "window-1", "on": false, "id": 1 });
    let view = harness.send("shell/mcp-servers#tools-1", off.clone());
    assert_eq!(harness.answer()["ok"], true, "{}", harness.answer());
    assert_eq!(view["chats"], json!({ "window-1": ["playwright"] }));
    assert!(!gets(&harness, "window-1", "playwright"));
    assert!(gets(&harness, "window-2", "playwright"));
    // It stays on for the rest, and a turn of it for all keeps the switch.
    assert_eq!(server(&view, "playwright")["enabled"], true);
    harness.send("shell", json!({ "disable": "playwright" }));
    harness.send("shell", json!({ "enable": "playwright" }));
    assert!(!gets(&harness, "window-1", "playwright"));
    // On again leaves no rule behind.
    let on = json!({ "switch": "playwright", "chat": "window-1", "on": true });
    assert_eq!(harness.send("shell", on)["chats"], json!({}));
    // A deleted chat's number may be taken again, its folder gone by then.
    harness.send("shell", off);
    let folder = harness.provider.mods.as_ref().unwrap().join("window-1");
    std::fs::remove_dir(&folder).unwrap();
    let view = harness.send("shell", json!({ "forget": "window-1" }));
    assert_eq!(view["chats"], json!({}));
    std::fs::create_dir(&folder).unwrap();
    assert!(gets(&harness, "window-1", "playwright"));
}

#[test]
fn only_managers_switch_a_chat_s_servers_and_only_a_chat_s() {
    let mut harness = Harness::new();
    harness.send("shell", json!({ "add": "playwright" }));
    for (from, chat, on) in [
        ("window-1", "window-1", json!(false)),
        ("shell", "../window-1", json!(false)),
        ("shell", "notes", json!(false)),
        ("shell", "window-9", json!(false)),
        ("shell", "window-1", json!("no")),
    ] {
        let switch = json!({ "switch": "playwright", "chat": chat, "on": on, "id": 1 });
        let view = harness.send(from, switch);
        assert_eq!(harness.answer()["ok"], false, "{from} {chat}");
        assert_eq!(view["chats"], json!({}));
    }
}

/// Where Sheprd's own settings keep a server to chosen folders, a new chat
/// does not get it until it is switched on there.
#[test]
fn a_server_kept_to_some_folders_is_off_in_a_new_chat() {
    let mut harness = Harness::new();
    harness.send("shell", json!({ "add": "playwright" }));
    let config = harness.provider.config.clone();
    config
        .edit(|settings| {
            let id = settings.find("playwright")?.id;
            settings.policies.entry(id).or_default().future = false;
            Ok(())
        })
        .unwrap();
    let on = json!({ "switch": "playwright", "chat": "window-2", "on": true });
    let view = harness.send("shell", on);
    assert_eq!(server(&view, "playwright")["new_chats"], false);
    assert_eq!(view["chats"], json!({ "window-2": [] }));
    // Forgetting the chat keeps Sheprd's own choice.
    harness.send("shell", json!({ "forget": "window-2" }));
    assert!(!gets(&harness, "window-2", "playwright"));
}

/// Claude and Codex may each have a server of the same name.
#[test]
fn an_import_is_the_one_of_the_agent_it_names() {
    let mut harness = Harness::new();
    let found = |source, url: &str| own::Found {
        source,
        server: Server {
            name: "shop".to_owned(),
            url: Some(url.to_owned()),
            enabled: true,
            ..Server::default()
        },
        limited: false,
    };
    harness.provider.imports = Some(vec![
        found("Claude", "https://claude.example.com/mcp"),
        found("Codex", "https://codex.example.com/mcp"),
    ]);
    let view = harness.send("shell", json!({}));
    let ids = [0, 1].map(|index| view["imports"][index]["id"].clone());
    assert_ne!(ids[0], ids[1]);
    // A name alone could be either's.
    for import in [
        json!({ "import": "shop", "id": "x" }),
        json!({ "import": "shop", "source": "Pi", "id": "x" }),
    ] {
        harness.send("shell", import);
        assert_eq!(harness.answer()["ok"], false);
    }
    // It became another since the user was asked, though it looks the same.
    harness.provider.imports.as_mut().unwrap()[0] =
        found("Claude", "https://claude.example.com/other");
    harness.send("shell", json!({ "import": ids[0], "id": "x" }));
    assert_eq!(harness.answer()["ok"], false);
    for import in [
        json!({ "import": ids[1] }),
        json!({ "import": "shop", "source": "Codex" }),
    ] {
        let view = harness.send("shell", import);
        let target = server(&view, "shop")["target"].as_str().unwrap();
        assert!(target.contains("codex.example.com"), "{target}");
        harness.send("shell", json!({ "remove": "shop" }));
    }
}

/// A view's row has at most 64 characters of key, its own prefix included.
#[test]
fn an_import_of_the_longest_name_has_a_short_id() {
    let server = Server {
        name: "s".repeat(64),
        command: Some("server".to_owned()),
        ..Server::default()
    };
    assert!(server.validate().is_ok());
    let found = own::Found {
        source: "Claude",
        server,
        limited: false,
    };
    assert!(crate::view::import_id(&found).len() <= 32);
}

/// What a chat's start gives it is saved as it returns, in place of what the
/// last chat of its name had.
#[test]
fn a_new_chat_begins_with_what_was_picked_for_it() {
    let mut harness = Harness::new();
    harness.send("shell", json!({ "add": "playwright" }));
    harness.send(
        "shell",
        json!({ "add": { "name": "notes", "command": "npx", "args": ["notes"] } }),
    );
    let off = json!({ "switch": "playwright", "chat": "window-1", "on": false });
    harness.send("shell", off);
    let config = harness.provider.config.clone();
    let mods = harness.provider.mods.clone().unwrap();
    let picks = [("notes".to_owned(), false), ("removed".to_owned(), false)];
    crate::chats::begin(&config, &mods, "window-1", &picks.into()).unwrap();
    assert!(gets(&harness, "window-1", "playwright"));
    assert!(!gets(&harness, "window-1", "notes"));
    assert!(gets(&harness, "window-2", "notes"));
    crate::chats::begin(&config, &mods, "window-1", &Default::default()).unwrap();
    assert!(gets(&harness, "window-1", "notes"));
    let evil = [("notes".to_owned(), false)].into();
    assert!(crate::chats::begin(&config, &mods, "../window-1", &evil).is_err());
}

#[test]
fn x_is_added_with_the_users_own_app_and_asks_for_every_scope() {
    let mut harness = Harness::new();
    let x = |view: &Value| {
        let presets = view["presets"].as_array().unwrap();
        presets.iter().find(|p| p["id"] == "x").unwrap().clone()
    };
    for add in [
        json!("x"),
        json!({ "service": "x", "client_id": " " }),
        json!({ "url": "https://api.x.com/mcp" }),
        json!({ "url": "https://api.x.com/mcp?read_only=true" }),
    ] {
        let view = harness.send("shell", json!({ "add": add, "id": 1 }));
        let answer = harness.answer();
        assert_eq!(answer["ok"], false);
        assert!(answer["error"].as_str().unwrap().contains("client ID"));
        assert_eq!(view["servers"], json!([]));
        assert_eq!(x(&view)["added"], false);
    }
    let view = harness.send(
        "shell",
        json!({ "add": { "service": "x", "client_id": " my-app " }, "id": 2 }),
    );
    let answer = harness.answer();
    assert_eq!(
        (&answer["ok"], &answer["name"]),
        (&json!(true), &json!("x"))
    );
    assert!(answer["binding"].is_string());
    assert_eq!(answer["binding"], server(&view, "x")["binding"]);
    assert_eq!(x(&view)["added"], true);
    assert_eq!(server(&view, "x")["preset"], "x");
    let settings = harness.provider.config.read().unwrap();
    let saved = &settings.find("x").unwrap().server;
    assert_eq!(saved.client_id.as_deref(), Some("my-app"));
    // No scope and no `read_only`: the sign-in asks for all the server advertises.
    assert_eq!(saved.url.as_deref(), Some("https://api.x.com/mcp"));
    assert_eq!(saved.app.scope, None);
}

#[cfg(unix)]
#[test]
fn unreadable_credentials_suppress_sign_in_until_the_store_recovers() {
    let mut harness = Harness::new();
    let store = harness._dir.path().join("mcp/mcp-credentials");
    std::fs::create_dir(&store).unwrap();
    let view = harness.send("shell", json!({ "add": "linear" }));
    let row = server(&view, "linear");
    assert_eq!(row["state"], "unknown");
    assert!(row.get("binding").is_none());
    assert!(!row["problem"].as_str().unwrap().contains("mcp-credentials"));
    std::fs::remove_dir(store).unwrap();
    let view = harness.send("shell", json!({ "look": true }));
    assert_eq!(server(&view, "linear")["state"], "sign_in");
}
