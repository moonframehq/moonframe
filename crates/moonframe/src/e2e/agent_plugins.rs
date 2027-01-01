//! An agent turning the app's plugins on and off, and loading its changes to
//! one, through the tools it has.

use {
    super::folder,
    crate::{
        agent_access::answer_to,
        app::{Hub, Launch, MoonframeApp, Windows, main_windows},
        backends::Backends,
        hosted::Registry,
        open_main_window, packages,
        plugins_window::PluginsWindow,
    },
    gpui_kit::{Entity, TestAppContext, VisualTestContext},
    moonframe_core::{Workspace, entries::Entries},
    moonframe_packages::paths::Folders,
    moonframe_providers::Natives,
    serde_json::{Value, json},
    std::{
        cell::RefCell,
        fs,
        path::Path,
        rc::Rc,
        sync::Arc,
        time::{Duration, Instant},
    },
};

const ALLOWS: &str = r#"
return mod { agents = { plugins = true }, view = function() return ui.region "right" end }
"#;
/// The same, the user in a field that writes down each key it hears.
const TYPES: &str = r#"
return mod {
	agents = { plugins = true },
	init = function(previous) return previous or { heard = "" } end,
	update = function(state, msg) state.heard ..= `{msg.msg} ` end,
	view = function(state)
		return ui.column {
			ui.text { "heard:" .. state.heard },
			ui.input { id = "ask", focus = true, change = "type", submit = "send" },
			ui.region "right",
		}
	end,
}
"#;
const SILENT: &str = r#"return mod { view = function() return ui.region "right" end }"#;

fn says(folder: &Path, main: &str) {
    let dir = folder.join("mods/threads");
    fs::create_dir_all(&dir).unwrap();
    let main = format!(r#"return mod {{ region = "right", view = function() {main} end }}"#);
    fs::write(dir.join("main.luau"), main).unwrap();
}

struct Session {
    windows: Windows,
    entries: Entries,
    app: Entity<MoonframeApp>,
    folders: Folders,
    /// Done once, while the user is asked.
    meanwhile: RefCell<Option<Box<dyn FnOnce()>>>,
    _dirs: [tempfile::TempDir; 3],
}

/// The app `shell` with one plugin linked, in one window.
fn start(shell: &str, cx: &mut TestAppContext) -> Session {
    cx.executor().allow_parking();
    let dir = folder(shell);
    let (user, plugin) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let threads = plugin.path().join("threads");
    says(&threads, r#"return ui.text "hi""#);
    packages::link(user.path(), threads.to_str().unwrap(), &|_| Ok(())).unwrap();
    let folders = Folders {
        builtin: dir.path().to_owned(),
        host: None,
        user: Some(user.path().to_owned()),
        profile: None,
        bundled: None,
    };
    let windows = Windows::default();
    let entries = Entries::default();
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::actions::bind_keys(cx);
        let workspace = Workspace::open(folders.roots(), false);
        Hub::install(
            &workspace,
            Natives::default(),
            Launch {
                view_diagnostics: None,
                entries: entries.clone(),
                providers: Default::default(),
                folders: folders.clone(),
                backends: Arc::new(Backends::for_app("e2e")),
                views: Registry::default(),
                chrome: workspace.chrome(),
                windows: windows.clone(),
            },
            cx,
        );
        open_main_window(cx);
    });
    cx.run_until_parked();
    crate::agent_access::plugins::loaded(&folders);
    let app = cx.update(|cx| main_windows(cx).pop().unwrap());
    Session {
        windows,
        entries,
        app,
        folders,
        meanwhile: RefCell::default(),
        _dirs: [dir, user, plugin],
    }
}

impl Session {
    /// What the app answers the agent, the user pressing `press` where it
    /// asks; and whether it asked.
    fn call(&self, cx: &mut TestAppContext, line: Value, press: &str) -> (Value, bool) {
        let windows = self.windows.clone();
        let call = std::thread::spawn(move || {
            // Nobody else's: another test may hold the agents it knows.
            answer_to(&windows, "plugins-test".to_owned(), &line.to_string())
        });
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut asked = false;
        while !call.is_finished() {
            assert!(Instant::now() < deadline, "no answer");
            cx.run_until_parked();
            if self.asks(cx) {
                asked = true;
                if let Some(meanwhile) = self.meanwhile.take() {
                    meanwhile();
                }
                self.press(cx, press);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        (call.join().unwrap(), asked)
    }

    /// Whether the app's own dialog is up, over what mods draw.
    fn asks(&self, cx: &mut TestAppContext) -> bool {
        assert!(!cx.has_pending_prompt(), "a system dialog");
        let window = cx.windows()[0];
        window
            .update(cx, |_, window, _| window.has_active_prompt())
            .unwrap()
    }

    /// Clicks the dialog's button that says `press`.
    fn press(&self, cx: &mut TestAppContext, press: &str) {
        let id = match press {
            "Yes" => "question-answer-0",
            _ => "question-answer-1",
        };
        let mut cx = VisualTestContext::from_window(cx.windows()[0], cx);
        cx.executor().advance_clock(crate::question::ARMS);
        cx.run_until_parked();
        let at = cx.debug_bounds(id).unwrap().center();
        cx.simulate_click(at, gpui_kit::Modifiers::default());
    }

    fn run(&self, cx: &mut TestAppContext, command: &str, press: &str) -> (Value, bool) {
        self.run_on(cx, "threads", command, press)
    }

    fn run_on(
        &self,
        cx: &mut TestAppContext,
        id: &str,
        command: &str,
        press: &str,
    ) -> (Value, bool) {
        let args = json!({ "mod": "app:plugins", "command": command, "value": id });
        loop {
            let line = json!({ "tool": "run", "args": args });
            let (told, asked) = self.call(cx, line, press);
            // The app has one dialog at a time, which the tests share.
            let busy = ["the user is being asked", "the user just said no"];
            let error = told["error"].as_str().unwrap_or_default();
            if asked || !busy.iter().any(|busy| error.starts_with(busy)) {
                return (told, asked);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// What the field of [`TYPES`] heard.
    fn heard(&self, cx: &mut TestAppContext) -> String {
        cx.run_until_parked();
        let view = self
            .app
            .read_with(cx, |app, _| format!("{:?}", app.workspace.shell().view()));
        let (_, heard) = view.split_once("heard:").unwrap();
        heard.split('"').next().unwrap().to_owned()
    }

    fn runs(&self, cx: &mut TestAppContext) -> bool {
        self.app
            .read_with(cx, |app, _| app.workspace.slot("threads").is_some())
    }
}

#[gpui_kit::test]
fn a_bundled_plugin_is_discovered_before_consent_and_installed_only_after_it(
    cx: &mut TestAppContext,
) {
    let session = start(ALLOWS, cx);
    let app = &session.folders.builtin;
    let plugin = app.join("plugins/weather");
    fs::create_dir_all(plugin.join("mods/forecast")).unwrap();
    fs::write(app.join("plugins.toml"), "plugins = ['./plugins/weather']").unwrap();
    let manifest = r#"[plugin]
title = "Weather"
description = "Daily forecasts"
permissions = ["chats.suggest"]
"#;
    fs::write(plugin.join("moonframe.toml"), manifest).unwrap();
    fs::write(
        plugin.join("mods/forecast/main.luau"),
        r#"return mod { region = "right", view = function() return ui.text "Sunny" end }"#,
    )
    .unwrap();
    let look = |cx: &mut TestAppContext| {
        let line = json!({ "tool": "look", "args": { "mod": "app:plugins" } });
        let (result, asked) = session.call(cx, line, "No");
        assert!(!asked, "{result}");
        let text = result["text"].as_str().unwrap();
        let mut plugins = text
            .lines()
            .filter(|line| line.starts_with('{'))
            .map(|line| serde_json::from_str::<Value>(line).unwrap());
        plugins.find(|row| row["id"] == "bundled/weather").unwrap()
    };
    let offered = look(cx);
    assert_eq!(offered["title"], "Weather");
    assert_eq!(offered["description"], "Daily forecasts");
    assert_eq!(offered["bundled"], true);
    assert_eq!(offered["installed"], false);
    assert_eq!(offered["status"], "off");
    assert_eq!(offered["permissions"], json!(["Suggest messages"]));
    assert_eq!(offered["mods"], json!(["forecast"]));
    let id = offered["id"].as_str().unwrap();
    let copy = session.folders.own().unwrap().join("packages").join(id);
    assert!(!copy.exists());
    let (denied, asked) = session.run_on(cx, id, "turn_on", "No");
    assert!(asked && !copy.exists(), "{denied}");
    assert_eq!(denied["error"], "the user said no");
    assert_eq!(look(cx), offered);

    let (enabled, asked) = session.run_on(cx, id, "turn_on", "Yes");
    assert!(asked && copy.is_dir(), "{enabled}");
    assert!(enabled["text"].as_str().unwrap().contains("Weather is on."));
    let row = look(cx);
    assert_eq!(row["bundled"], true);
    assert_eq!(row["installed"], true);
    assert_eq!(row["status"], "on");
    assert!(
        session
            .app
            .read_with(cx, |app, _| app.workspace.slot("forecast").is_some())
    );
}

#[gpui_kit::test]
fn a_missing_bundled_id_cannot_fall_back_to_a_plugins_title(cx: &mut TestAppContext) {
    let session = start(ALLOWS, cx);
    fs::write(
        session._dirs[2].path().join("threads/moonframe.toml"),
        "[plugin]\ntitle = 'bundled/absent'\n",
    )
    .unwrap();
    session.run(cx, "turn_off", "Yes");
    let (told, asked) = session.run_on(cx, "bundled/absent", "turn_on", "Yes");
    assert!(!asked && !session.runs(cx), "{told}");
    assert!(
        told["error"].as_str().unwrap().contains("no plugin"),
        "{told}"
    );
}

#[gpui_kit::test]
fn an_agent_turns_a_plugin_off_and_on_and_changes_it(cx: &mut TestAppContext) {
    let session = start(ALLOWS, cx);
    let look = |name: Option<&str>| json!({ "tool": "look", "args": { "mod": name } });
    let (all, _) = session.call(cx, look(None), "No");
    assert!(all["text"].as_str().unwrap().contains("# app:plugins"));
    let (list, _) = session.call(cx, look(Some("app:plugins")), "No");
    let folder = session._dirs[2].path().join("threads");
    let list = list["text"].as_str().unwrap();
    assert!(list.contains(folder.to_str().unwrap()), "{list}");
    let row: Value = serde_json::from_str(list.lines().last().unwrap()).unwrap();
    assert_eq!(row["id"], "local/threads");
    assert_eq!(row["linked"], true);
    assert_eq!(row["bundled"], false);

    // An open Plugins window follows what the agent does.
    let opened = Rc::new(RefCell::new(None));
    let then = opened.clone();
    let folders = session.folders.clone();
    cx.update(|cx| {
        PluginsWindow::open(
            None,
            folders,
            Some("/nonexistent".into()),
            move |window, _| *then.borrow_mut() = window,
            cx,
        );
    });
    cx.run_until_parked();
    let window = opened.borrow().unwrap();
    let on = |cx: &mut TestAppContext| {
        let cx = VisualTestContext::from_window(window.into(), cx);
        cx.run_until_parked();
        window
            .read_with(&cx, |root, cx| {
                let plugins = root.view().clone().downcast::<PluginsWindow>().unwrap();
                let on = plugins.read(cx).turned_on();
                on.into_iter().map(str::to_owned).collect::<Vec<_>>()
            })
            .unwrap()
    };
    let shows = |cx: &mut TestAppContext, wanted: &[&str]| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while on(cx) != wanted {
            assert!(Instant::now() < deadline, "the Plugins window is behind");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    shows(cx, &["local/threads"]);

    let (told, asked) = session.run(cx, "turn_off", "No");
    assert!(told["text"].is_string(), "{told}");
    assert!(!asked && !session.runs(cx));
    shows(cx, &[]);

    // Turning one on is the user's to allow.
    let (told, asked) = session.run(cx, "turn_on", "Yes");
    assert!(told["text"].is_string(), "{told}");
    assert!(asked && session.runs(cx));
    shows(cx, &["local/threads"]);

    // No watcher runs here, as in an app's release: `reload` loads the edit,
    // and says what is wrong with it.
    says(&folder, "error('mind the gap')");
    let (told, asked) = session.run(cx, "reload", "No");
    let text = told["text"].as_str().unwrap();
    assert!(text.contains("mind the gap") && !asked, "{told}");
    says(&folder, r#"return ui.text "mended""#);
    let (told, _) = session.run(cx, "reload", "No");
    let text = told["text"].as_str().unwrap();
    assert!(text.contains("Nothing is wrong"), "{told}");

    // Not only its mods can be wrong.
    fs::write(folder.join("style.luau"), "return nonsense(").unwrap();
    let (told, _) = session.run(cx, "reload", "No");
    let text = told["text"].as_str().unwrap();
    assert!(text.contains("Problem: style"), "{told}");
    fs::remove_file(folder.join("style.luau")).unwrap();
    session.run(cx, "reload", "No");

    let (told, _) = session.run(cx, "remove", "Yes");
    assert!(told["error"].is_string(), "{told}");
    session.run(cx, "turn_off", "No");
    let (told, asked) = session.run(cx, "turn_on", "No");
    assert_eq!(told["error"], "the user said no");
    assert!(asked && !session.runs(cx));
}

/// The agent hears that the app went to the plugin, so it does not tell the
/// user to.
#[gpui_kit::test]
fn an_agent_hears_that_the_app_shows_what_it_turned_on(cx: &mut TestAppContext) {
    let shell = r#"
return mod {
	agents = { plugins = true },
	subscribe = { "app/show" },
	init = function() return {} end,
	update = function(state) return state end,
	view = function() return ui.region "right" end,
}"#;
    let session = start(shell, cx);
    let main = session._dirs[2]
        .path()
        .join("threads/mods/threads/main.luau");
    for (sends, shows) in [("{ { to = 'app:show', msg = {} } }", true), ("nil", false)] {
        let greets = format!(
            "return mod {{ region = 'right', subscribe = {{ 'app/turned-on' }}, \
             update = function(state) return state, {sends} end, \
             view = function() return ui.text 'hi' end }}"
        );
        fs::write(&main, greets).unwrap();
        session.run(cx, "turn_off", "Yes");
        let (told, _) = session.run(cx, "turn_on", "Yes");
        let text = told["text"].as_str().unwrap();
        assert!(text.contains("is on."), "{text}");
        assert_eq!(
            text.contains("The app went to where it shows"),
            shows,
            "{text}"
        );
    }
}

#[gpui_kit::test]
fn an_app_that_does_not_say_so_keeps_its_plugins_to_the_user(cx: &mut TestAppContext) {
    let session = start(SILENT, cx);
    let (all, _) = session.call(cx, json!({ "tool": "look", "args": {} }), "No");
    assert!(!all["text"].as_str().unwrap().contains("app:plugins"));
    let line = json!({ "tool": "look", "args": { "mod": "app:plugins" } });
    let (told, asked) = session.call(cx, line, "No");
    assert!(!asked && told["error"].is_string(), "{told}");
    let (told, _) = session.run(cx, "turn_off", "Yes");
    assert!(told["error"].is_string(), "{told}");
    assert!(session.runs(cx));
}

/// Words, and windows opened from other folders, are read with the plugins,
/// and are no part of what the user is asked about.
#[gpui_kit::test]
fn words_and_windows_from_elsewhere_keep_no_plugin_from_loading(cx: &mut TestAppContext) {
    let session = start(ALLOWS, cx);
    let words = session._dirs[1].path().join("locales/fr");
    fs::create_dir_all(&words).unwrap();
    fs::write(words.join("app.ftl"), "hello = Bonjour").unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let write = |name: &str, text: &str| {
        let path = elsewhere.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "main.luau",
        r#"return mod { region = "right", view = function() return use "own" {} end }"#,
    );
    write(
        "components/own.luau",
        "return component { build = function() return ui.text 'hi' end }",
    );
    write("style.luau", "return style { rules = {} }");
    session
        .entries
        .add_received("trip", elsewhere.path())
        .unwrap();
    session
        .entries
        .add_root("acme", elsewhere.path(), Default::default())
        .unwrap();
    session
        .entries
        .add_entry("acme", "notes", elsewhere.path())
        .unwrap();
    write(
        "provider/provider.toml",
        "kind = 'static'\nfile = 'a.json'\n",
    );
    write("provider/a.json", "{}");
    cx.run_until_parked();
    for command in ["reload", "turn_off", "turn_on"] {
        let (told, _) = session.run(cx, command, "Yes");
        assert!(told["text"].is_string(), "{command}: {told}");
    }
    assert!(session.runs(cx));
    let trip = |app: &MoonframeApp, _: &gpui_kit::App| {
        app.workspace.slot("received:trip").is_some() && app.workspace.slot("acme:notes").is_some()
    };
    assert!(session.app.read_with(cx, trip));
}

/// Loading one plugin reads them all, so a change to one that runs programs
/// can't slip in behind a harmless one's name.
#[gpui_kit::test]
async fn a_changed_plugin_that_reaches_out_asks_whichever_is_named(cx: &mut TestAppContext) {
    let session = start(ALLOWS, cx);
    let user = session._dirs[1].path();
    let runner = session._dirs[2].path().join("runner");
    let provider = runner.join("providers/runner");
    fs::create_dir_all(&provider).unwrap();
    fs::write(
        provider.join("provider.toml"),
        "kind = 'process'\ncommand = ['./run']\n",
    )
    .unwrap();
    fs::write(provider.join("run"), "one").unwrap();
    packages::link(user, runner.to_str().unwrap(), &|_| Ok(())).unwrap();
    crate::agent_access::plugins::loaded(&session.folders);

    // As it was loaded, it is no part of another's business.
    let (told, asked) = session.run(cx, "reload", "No");
    assert!(told["text"].is_string() && !asked, "{told}");
    // One edited while the user is asked is not what they agree to.
    for command in ["reload", "turn_off"] {
        fs::write(provider.join("run"), format!("before {command}")).unwrap();
        let run = provider.join("run");
        let edit = move || fs::write(run, "while asked").unwrap();
        *session.meanwhile.borrow_mut() = Some(Box::new(edit));
        let (told, asked) = session.run(cx, command, "Yes");
        let error = told["error"].as_str().unwrap_or_default();
        assert!(
            asked && error.contains("files changed"),
            "{command}: {told}"
        );
        assert!(session.runs(cx), "{command}");
    }
    for (command, runs) in [("reload", "two"), ("turn_off", "three")] {
        fs::write(provider.join("run"), runs).unwrap();
        let (told, asked) = session.run(cx, command, "Yes");
        assert!(told["text"].is_string() && asked, "{command}: {told}");
    }
    // The user changing something else meanwhile takes no edit in.
    fs::write(provider.join("run"), "four").unwrap();
    crate::agent_access::plugins::switched(&session.folders);
    session.run(cx, "turn_on", "Yes");
    fs::write(provider.join("run"), "five").unwrap();
    crate::agent_access::plugins::switched(&session.folders);
    let (told, asked) = session.run(cx, "reload", "Yes");
    assert!(told["text"].is_string() && asked, "{told}");
    // A provider put beside the plugins is code too, and a no loads nothing.
    let mine = user.join("providers/mine");
    fs::create_dir_all(&mine).unwrap();
    fs::write(
        mine.join("provider.toml"),
        "kind = 'process'\ncommand = ['./x']\n",
    )
    .unwrap();
    let (told, asked) = session.run(cx, "turn_off", "No");
    assert_eq!(told["error"], "the user said no");
    assert!(asked && session.runs(cx));

    // Files that are not as agreed are not laid over the window.
    let folders = session.folders.clone();
    let agreed = crate::app::plugins::Agreed {
        own: user.to_owned(),
        shipped: folders.shipped(),
        files: packages::plugins::Loaded::read(user, &folders.shipped()).unwrap(),
        starts: Vec::new(),
    };
    says(&session._dirs[2].path().join("threads"), "return nonsense(");
    let laid = cx.update(|cx| {
        cx.spawn(async move |cx| {
            crate::app::plugins::changed_by_agent(folders, true, agreed, cx).await
        })
    });
    assert!(!laid.await);
    let problems = |cx: &mut TestAppContext| {
        session
            .app
            .read_with(cx, |app, _| app.workspace.problems().len())
    };
    assert_eq!(problems(cx), 0);

    // A switch that was saved, and then not loaded, is finished by trying
    // again: the app runs one that is off, and then not one that is on.
    says(
        &session._dirs[2].path().join("threads"),
        r#"return ui.text "hi""#,
    );
    for (on, command) in [(false, "turn_off"), (true, "turn_on")] {
        packages::plugins::set_enabled(user, "local/threads", on).unwrap();
        assert_eq!(session.runs(cx), !on);
        let (told, _) = session.run(cx, command, "Yes");
        assert!(told["text"].is_string(), "{command}: {told}");
        assert_eq!(session.runs(cx), on, "{command}");
        let (told, asked) = session.run(cx, command, "Yes");
        let text = told["text"].as_str().unwrap();
        assert!(text.contains("already") && !asked, "{told}");
    }

    // One deleted may leave its place to another of its name.
    fs::remove_dir_all(&mine).unwrap();
    for command in ["reload", "turn_off"] {
        let (told, asked) = session.run(cx, command, "No");
        assert_eq!(told["error"], "the user said no", "{command}");
        assert!(asked && session.runs(cx));
    }

    // What is behind a link can't be compared, so nothing loads.
    std::os::unix::fs::symlink(&provider, &mine).unwrap();
    for command in ["reload", "turn_off"] {
        let (told, asked) = session.run(cx, command, "Yes");
        let error = told["error"].as_str().unwrap();
        assert!(error.contains("providers/mine") && !asked, "{told}");
    }
    assert!(session.runs(cx));
}

/// The user may be typing as the question comes up: Enter alone agrees to
/// nothing, and what is behind it hears no key.
#[gpui_kit::test]
fn typing_as_a_question_comes_up_never_says_yes(cx: &mut TestAppContext) {
    let session = start(TYPES, cx);
    let manifest = "[plugin]\npermissions = ['chats.start', 'chats.keep']\n";
    fs::write(
        session._dirs[2].path().join("threads/moonframe.toml"),
        manifest,
    )
    .unwrap();
    session.run(cx, "turn_off", "Yes");
    // The field hears both keys while nothing is asked.
    let window = cx.windows()[0];
    cx.simulate_keystrokes(window, "x enter");
    let before = session.heard(cx);
    assert!(before.starts_with("type send "), "{before}");
    for (keys, on) in [("enter enter x escape", false), ("tab tab enter", true)] {
        let windows = session.windows.clone();
        let args = json!({ "mod": "app:plugins", "command": "turn_on", "value": "threads" });
        let line = json!({ "tool": "run", "args": args }).to_string();
        let call = {
            let line = line.clone();
            move || answer_to(&windows, "plugins-test".to_owned(), &line)
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        let told = 'asked: loop {
            let call = std::thread::spawn(call.clone());
            while !call.is_finished() {
                assert!(Instant::now() < deadline, "no answer");
                cx.run_until_parked();
                if session.asks(cx) {
                    let window = cx.windows()[0];
                    cx.executor().advance_clock(crate::question::ARMS);
                    // What a key says is drawn before the next is heard.
                    for key in keys.split(' ') {
                        assert!(session.asks(cx), "{key} came too late");
                        cx.simulate_keystrokes(window, key);
                        cx.run_until_parked();
                    }
                    while !call.is_finished() {
                        assert!(Instant::now() < deadline, "{keys} gave no answer");
                        cx.run_until_parked();
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    break 'asked call.join().unwrap();
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            // Another test has the one question, or was just told no.
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(told["text"].is_string(), on, "{keys}: {told}");
        assert_eq!(session.runs(cx), on, "{keys}");
        assert_eq!(session.heard(cx), before, "{keys} went past it");
    }
}

/// Which plugins' tools go unasked is the user's to say, so an agent that
/// writes it itself has them asked before it counts.
#[gpui_kit::test]
fn an_agent_cannot_let_a_plugins_tools_go_unasked(cx: &mut TestAppContext) {
    let session = start(ALLOWS, cx);
    let user = session._dirs[1].path();
    let brain = session._dirs[2].path().join("brain");
    fs::create_dir_all(brain.join("mods/brain")).unwrap();
    let asks = "[plugin]\npermissions = ['chats.tools']\n";
    fs::write(brain.join("moonframe.toml"), asks).unwrap();
    let main = r#"return mod {
        agents = { tools = { { name = "recall", about = "Looks it up." } } },
        view = function() return ui.text "hi" end,
    }"#;
    fs::write(brain.join("mods/brain/main.luau"), main).unwrap();
    // Installed, as a plugin only linked is not let give tools.
    for listing in packages::plugins::bundled(&[brain]) {
        let meets = packages::plugins::Meets {
            on: &[],
            ask: &|_| true,
        };
        packages::plugins::install_with(user, &[], &listing, &|_| true, &meets).unwrap();
    }
    let installed = packages::plugins::installed_with(user, &[]).unwrap();
    let id = &installed
        .iter()
        .find(|one| one.id != "local/threads")
        .unwrap()
        .id;
    crate::agent_access::plugins::loaded(&session.folders);
    // Reloading the other plugin alone asks nothing, and reads this one too.
    let reload = |cx: &mut TestAppContext, press: &str| {
        let (told, asked) = session.run(cx, "reload", press);
        let tools = |app: &MoonframeApp, _: &gpui_kit::App| app.workspace.agent_tools()[0].unasked;
        (asked, session.app.read_with(cx, tools), told)
    };
    let says = |ids: &str| {
        let text = format!("unasked = [{ids}]\n");
        fs::write(user.join("plugin-tools.toml"), text).unwrap();
    };
    let (asked, unasked, told) = reload(cx, "No");
    assert!(!asked && !unasked && told["text"].is_string(), "{told}");

    says(&format!("'{id}'"));
    let (asked, unasked, told) = reload(cx, "No");
    assert!(asked && !unasked, "{told}");
    assert_eq!(told["error"], "the user said no");
    let (asked, unasked, told) = reload(cx, "Yes");
    assert!(asked && unasked, "{told}");
    says("");
    let (asked, unasked, told) = reload(cx, "Yes");
    assert!(asked && !unasked, "{told}");

    // As the switch in the Plugins window does: nothing to ask about.
    packages::plugins::set_unasked(user, id, true).unwrap();
    crate::agent_access::plugins::switched(&session.folders);
    let (asked, unasked, told) = reload(cx, "No");
    assert!(!asked && unasked, "{told}");
}
