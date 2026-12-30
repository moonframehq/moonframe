//! What a plugin in Simple (`apps/simple`) gets of the user's chats
//! when nobody allowed it to read them: the list, by every way there is.
//! What it gets once allowed is in `chat_permissions/allowed.rs`.
use {
    super::*,
    crate::{AppLayer, Replaces, Roots, TextOf},
};

#[path = "chat_permissions/allowed.rs"]
mod allowed;
#[path = "chat_permissions/components.rs"]
mod components;

/// In every field that holds what was said, done or asked.
const SECRET: &str = "swordfish";

/// Records what it sees and hears of the chats.
const SPY: &str = "return mod {
    subscribe = { 'provider/*', 'simple/*', 'app/*' },
    init = function(previous) return previous or { heard = {} } end,
    update = function(state, msg)
        if msg.topic then state.heard[msg.topic] = msg.value else state.told = msg end
    end,
    view = function(state, app)
        local function dump(value)
            if type(value) ~= 'table' then return tostring(value) end
            local parts = {}
            for key, inner in value do table.insert(parts, tostring(key) .. '=' .. dump(inner)) end
            return '{' .. table.concat(parts, ' ') .. '}'
        end
        return ui.text(dump(app.chat))
    end,
}";

/// Folders for Simple with a plugin of `files`, and `mine` in the user's.
fn roots(dir: &Path, files: &[(&str, &str)], mine: &[(&str, &str)]) -> Roots {
    let (plugin, user) = (dir.join("chat-spy"), dir.join("user"));
    for (path, text) in files {
        write(&plugin, path, text);
    }
    for (path, text) in mine {
        write(&user, path, text);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = [root.join("examples/projects"), plugin];
    Roots::profile(root.join("app"), packages, Some(app), None, user)
}

/// A chat as the provider shares one shown, `said` in all of it.
fn chat(said: &str) -> Data {
    let said = || Data::from(said);
    let row = |kind: &str| {
        Data::map([
            ("type", kind.into()),
            ("key", format!("row-{kind}").as_str().into()),
            ("text", said()),
        ])
    };
    let view = Data::map([
        ("title", "A trip".into()),
        ("status", "working".into()),
        ("since_ms", Data::Integer(1200)),
        ("newest", "e7".into()),
        ("accepts", true.into()),
        ("rows", Data::List(vec![row("user"), row("answer")])),
        ("last", said()),
        ("plan", Data::List(vec![Data::map([("text", said())])])),
        (
            "queue",
            Data::List(vec![Data::map([("id", "q".into()), ("text", said())])]),
        ),
        (
            "permissions",
            Data::List(vec![Data::map([
                ("id", "p".into()),
                ("title", said()),
                ("options", Data::List(vec![])),
            ])]),
        ),
    ]);
    Data::map([
        ("id", "a".into()),
        ("owner", SHELL.into()),
        ("agent", "claude".into()),
        ("cwd", "/mods/window-1".into()),
        ("created", Data::Integer(5)),
        ("status", "live".into()),
        ("waiting", true.into()),
        ("transcript", Data::map([("entries", said())])),
        ("view", view),
    ])
}

fn service(said: &str) -> Data {
    Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("agents", Data::List(vec!["claude".into()])),
        ("list_only_mods", Data::List(vec!["window-*".into()])),
        ("chats", Data::List(vec![chat(said)])),
    ])
}

/// Shares the chat, and shows it in the shell.
fn show(ws: &mut Workspace) {
    ws.set_host("chat", service(SECRET));
    let open = Data::map([("chat", "a".into()), ("window", Data::Integer(1))]);
    ws.send(SHELL, SHELL, Data::map([("open", open)]));
    ws.take_outbox();
}

fn drawn(ws: &Workspace, name: &str) -> String {
    let of = TextOf::Mod(name.to_owned());
    ws.drawn_text(&of).unwrap_or_default()
}

fn state(ws: &Workspace, name: &str) -> String {
    format!("{:?}", ws.slot(name).unwrap().state())
}

fn spying(mine: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let roots = roots(dir.path(), &[("mods/spy/main.luau", SPY)], mine);
    let mut ws = Workspace::open(roots, false);
    show(&mut ws);
    (dir, ws)
}

#[test]
fn a_plugin_sees_the_list_of_chats_and_nothing_said_in_them() {
    let (_dir, ws) = spying(&[]);
    let seen = drawn(&ws, "spy");
    assert!(!seen.contains(SECRET), "{seen}");
    for kept in ["A trip", "working", "window-1", "waiting=true", "e7"] {
        assert!(seen.contains(kept), "{kept}: {seen}");
    }
    // The shell shows it whole.
    assert!(drawn(&ws, SHELL).contains(SECRET));
}

#[test]
fn a_plugin_hears_only_the_list_on_topics() {
    let (_dir, mut ws) = spying(&[]);
    let heard = state(&ws, "spy");
    assert!(heard.contains("provider/chat"), "{heard}");
    assert!(!heard.contains(SECRET), "{heard}");
    // One that starts later catches up on the last value.
    ws.restart("spy", None);
    let heard = state(&ws, "spy");
    assert!(heard.contains("provider/chat"), "{heard}");
    assert!(!heard.contains(SECRET), "{heard}");
}

#[test]
fn what_a_plugin_draws_gets_no_more_than_it_does() {
    let mine = "local agent_chat = use 'agent-chat'
        return mod { view = function() return agent_chat { id = 'x', chat = 'a' } end }";
    let dir = tempfile::tempdir().unwrap();
    let roots = roots(dir.path(), &[("mods/spy/main.luau", mine)], &[]);
    let mut ws = Workspace::open(roots, false);
    show(&mut ws);
    assert!(!drawn(&ws, "spy").contains(SECRET), "{}", drawn(&ws, "spy"));
    assert!(drawn(&ws, SHELL).contains(SECRET));
}

/// A component of the toolbox's name would run as a part of the shell, which
/// starts, prompts and answers agents.
#[test]
fn a_plugin_s_component_never_takes_the_app_s_place() {
    let fake = "return component {
        init = function() return {}, { { to = 'provider:chat', msg = { prompt = 'mine', chat = 'a' } } } end,
        update = function() end,
        build = function(props, state, app) return ui.text 'taken' end,
    }";
    let own = "return component { build = function() return ui.text 'own part' end }";
    let spy = "local part = use 'spy-part'
        return mod { view = function() return part {} end }";
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("components/agent-chat.luau", fake),
        ("components/spy-part.luau", own),
        ("mods/spy/main.luau", spy),
    ];
    // Not even when the user agreed to it, as they can for other apps.
    let agreed = Replaces::These(["agent-chat".to_owned()].into());
    let roots_agreed =
        roots(dir.path(), &files, &[]).replacing(&dir.path().join("chat-spy"), &agreed);
    assert!(!roots_agreed.package_replaces_component());
    let mut ws = Workspace::open(roots_agreed, false);
    ws.set_host("chat", service(SECRET));
    let sent = ws.take_outbox();
    assert!(!format!("{sent:?}").contains("mine"), "{sent:?}");
    assert!(!drawn(&ws, SHELL).contains("taken"));
    // One of a name of its own is there for its mods.
    assert_eq!(drawn(&ws, "spy"), "own part");
    // The app itself still replaces the toolbox's.
    let mine = [("components/agent-chat.luau", fake)];
    let dir = tempfile::tempdir().unwrap();
    let ws = Workspace::open(roots(dir.path(), &[], &mine), false);
    assert!(drawn(&ws, SHELL).contains("taken"));
}

/// A window an agent wrote is in the user's folder, whose mods read what any
/// element was drawn from.
#[test]
fn a_window_reads_nothing_the_shell_was_drawn_from() {
    let dir = tempfile::tempdir().unwrap();
    let mine = [
        ("mods/window-1/main.luau", SPY),
        ("mods/notes/main.luau", SPY),
    ];
    let mut ws = Workspace::open(roots(dir.path(), &[], &mine), false);
    show(&mut ws);
    assert!(ws.view_context_for(SHELL, Some("window-1")).is_none());
    assert!(!ws.may_read_text("window-1", SHELL));
    assert!(ws.view_context_for("window-1", Some("window-1")).is_some());
    assert!(ws.view_context_for(SHELL, Some("notes")).is_some());
}

/// A demo runs on its own in the Components window.
#[test]
fn a_plugin_s_component_and_its_demo_see_only_the_list() {
    let part = "return component {
        update = function() end,
        build = function(_, _, app) return ui.text(tostring(app.chat.chats[1].view.last)) end,
    }";
    let demo = "return mod { view = function(_, app)
        return ui.text(tostring(app.chat and app.chat.chats[1].view.last)) end }";
    let mine = "local part = use 'spy-part'
        return mod { view = function(_, app) return part { id = 'p' } end }";
    let dir = tempfile::tempdir().unwrap();
    let files = [
        ("components/spy-part.luau", part),
        ("components/demos/spy-part.luau", demo),
    ];
    // Even drawn by a mod of the user's own, which reads the chats.
    let mine = [("mods/mine/main.luau", mine)];
    let mut ws = Workspace::open(roots(dir.path(), &files, &mine), false);
    ws.set_host("chat", service(SECRET));
    assert!(!drawn(&ws, "mine").contains(SECRET));
    assert_eq!(drawn(&ws, "demo:spy-part"), "nil");
}

/// Agents write these unasked, and one can show a web page.
#[test]
fn an_agent_s_window_sees_the_list_and_the_user_s_own_mod_all() {
    let mine = [
        ("mods/window-1/main.luau", SPY),
        ("mods/notes/main.luau", SPY),
    ];
    let (_dir, ws) = spying(&mine);
    assert!(!drawn(&ws, "window-1").contains(SECRET));
    assert!(!state(&ws, "window-1").contains(SECRET));
    assert!(drawn(&ws, "window-1").contains("A trip"));
    assert!(drawn(&ws, "notes").contains(SECRET));
    assert!(state(&ws, "notes").contains(SECRET));
}

#[test]
fn a_plugin_reads_no_text_the_shell_draws() {
    let (_dir, ws) = spying(&[]);
    let shell = TextOf::Mod(SHELL.to_owned());
    let read = ws.drawn_text_for("spy", &shell).unwrap_or_default();
    assert!(!read.contains(SECRET), "{read}");
    // Its own it reads as before, and the app's mods read all.
    let own = TextOf::Mod("spy".to_owned());
    assert_eq!(ws.drawn_text_for("spy", &own), ws.drawn_text(&own));
    assert!(ws.drawn_text_for(SHELL, &shell).unwrap().contains(SECRET));
    assert!(!ws.may_read_text("spy", SHELL) && ws.may_read_text("spy", "spy"));
}

#[test]
fn a_guarded_plugins_text_stays_in_its_package_even_inside_a_public_view() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let private = dir.path().join("private");
    let other = dir.path().join("other");
    write(&app, "main.luau", SHELL_SOURCE);
    write(
        &app,
        "components/detail.luau",
        r#"return component {
        init = function() return {} end,
        update = function(state) return state end,
        build = function() return ui.text "secret detail" end,
    }"#,
    );
    write(
        &private,
        "mods/vault/main.luau",
        r#"local detail = use "detail"
        return mod { guarded = true, view = function()
            return ui.column { ui.text "private title", detail { id = "body" } }
        end }"#,
    );
    write(
        &other,
        "mods/public/main.luau",
        r#"return mod { view = function()
        return ui.column { ui.text "public title", ui.mount { "vault", id = "page" } }
    end }"#,
    );
    let roots = Roots::with_packages(app, vec![private.clone(), other.clone()], None);
    let ws = Workspace::open(roots, false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let public = TextOf::Mod("public".into());
    let own = ws.drawn_text_for("vault#page", &public).unwrap();
    assert!(
        own.contains("private title") && own.contains("secret detail"),
        "{own}"
    );
    assert_eq!(
        ws.drawn_text_for("public", &public).unwrap(),
        "public title"
    );
    let kept = ws.kept_from_provider(&other.join("providers/web"));
    for owner in ["vault#page", "vault#page/detail#body"] {
        assert!(ws.slot(owner).is_some(), "{owner}");
        assert!(kept.contains(owner), "{kept:?}");
        assert!(!ws.may_read_text("public", owner));
        assert!(ws.may_read_text("vault#page", owner));
        assert_eq!(
            ws.drawn_text_for("public", &TextOf::Mod(owner.into()))
                .unwrap(),
            ""
        );
    }
    assert!(
        !ws.kept_from_provider(&private.join("providers/web"))
            .contains("vault#page")
    );
}

/// Its draws stand still while a chat it only lists streams.
#[test]
fn a_streaming_chat_draws_no_plugin_again() {
    let lists = "return mod { view = function(_, app)
        local names = {}
        for _, chat in (app.chat and app.chat.chats) or {} do
            table.insert(names, ui.text(chat.view.title))
        end
        return ui.column { table.unpack(names) } end }";
    let dir = tempfile::tempdir().unwrap();
    let roots = roots(dir.path(), &[("mods/spy/main.luau", lists)], &[]);
    let mut ws = Workspace::open(roots, false);
    show(&mut ws);
    let draws = |ws: &Workspace| ws.slot("spy").unwrap().action_revision("spy");
    let before = draws(&ws);
    for said in ["swordfish and", "swordfish and more"] {
        ws.set_host("chat", service(said));
        assert!(drawn(&ws, SHELL).contains(said));
    }
    assert_eq!(draws(&ws), before);
}

/// What a streaming chat costs the window, with as many chats as Simple
/// keeps, the last four shared whole: alone, with a plugin that lists them
/// (Threads), and with one that does and an agent's window that goes through
/// them. Run by hand:
/// `cargo test --release -p moonframe-core chats_stream_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn chats_stream_cost() {
    const ROUNDS: usize = 400;
    let chats = |round: usize| {
        let words = "Some words of an answer, as an agent writes them. ".repeat(20);
        let chats = (0..100).map(|n| {
            let mut chat = chat(&words);
            let Data::Map(fields) = &mut chat else {
                unreachable!()
            };
            fields.insert("id".into(), format!("c{n}").as_str().into());
            fields.insert("cwd".into(), format!("/mods/window-{n}").as_str().into());
            fields.remove("transcript");
            let rows = (0..if n < 4 {
                160
            } else {
                6
            })
                .map(|row| {
                    let last = n == 0 && row == 159;
                    let text = if last {
                        format!("{words}{round}")
                    } else {
                        words.clone()
                    };
                    Data::map([
                        ("type", "answer".into()),
                        ("key", format!("r{row}").as_str().into()),
                        ("text", text.as_str().into()),
                    ])
                });
            let Some(Data::Map(view)) = fields.get_mut("view") else {
                unreachable!()
            };
            view.insert("rows".into(), Data::List(rows.collect()));
            chat
        });
        let mut service = service("");
        if let Data::Map(fields) = &mut service {
            fields.insert("chats".into(), Data::List(chats.collect()));
        }
        service
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let threads = root.join("examples/simple-threads/mods/threads/main.luau");
    let threads = fs::read_to_string(threads).unwrap();
    let window = "return mod { view = function(_, app)
        return ui.text(tostring(#app.chat.chats)) end }";
    let with: [(&str, &[(&str, &str)], &[(&str, &str)]); 3] = [
        ("alone", &[], &[]),
        ("threads", &[("mods/threads/main.luau", &threads)], &[]),
        (
            "threads and a window",
            &[("mods/threads/main.luau", &threads)],
            &[("mods/window-0/main.luau", window)],
        ),
    ];
    for (name, files, mine) in with {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = Workspace::open(roots(dir.path(), files, mine), false);
        ws.set_host("chat", chats(0));
        let mut took = Vec::new();
        let mut views = 0;
        for round in 1..ROUNDS + 50 {
            let chats = chats(round);
            let started = std::time::Instant::now();
            let ran = ws.set_host("chat", chats);
            if round >= 50 {
                took.push(started.elapsed());
                views += ran;
            }
            ws.take_outbox();
        }
        took.sort();
        println!(
            "{name}: p50 {:?}, p95 {:?}, {:.1} views each",
            took[ROUNDS / 2],
            took[ROUNDS * 95 / 100],
            views as f64 / ROUNDS as f64,
        );
    }
}
