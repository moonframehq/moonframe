//! Who publishes on `provider:events`: the app says whose mod asks at every
//! message, and refuses what another package's component sends
//! (`workspace/publishers.rs`).
use {
    super::{
        plugin_packages::{data, sent},
        *,
    },
    crate::Roots,
    serde_json::{Value, json},
};

const PUBLISH: &str = "{ to = 'provider:events', msg = { publish = 'reading', id = 4 } }";

fn publishes(kind: &str, draw: &str, body: &str) -> String {
    format!(
        "return {kind} {{
            init = function() return {{}} end,
            update = function(state, msg)
                if msg == 'ask' then return state, {{ {PUBLISH} }} end
                if msg == 'follow' then
                    return state, {{ {{ to = 'provider:events', msg = {{ follow = 'weather/x' }} }} }}
                end
                state.told = msg
                return state
            end,
            {draw} = function() return {body} end,
        }}"
    )
}

/// A mod that draws `body`.
fn module(body: &str) -> String {
    publishes("mod", "view", body)
}

fn component() -> String {
    publishes("component", "build", "ui.text 'row'")
}

struct App {
    dir: tempfile::TempDir,
    ws: Workspace,
}

impl App {
    /// The packages `packages`, laid in this order, over `files`.
    fn open(packages: &[&str], files: &[(&str, String)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        write(path, "app/main.luau", &module("ui.text 'app'"));
        for (file, text) in files {
            write(path, file, text);
        }
        let roots = Roots::with_packages(
            path.join("app"),
            packages.iter().map(|name| path.join(name)),
            Some(path.join("user")),
        );
        let ws = Workspace::open(roots, false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        Self { dir, ws }
    }

    fn say(&mut self, from: &str, what: &str) -> Vec<Data> {
        assert!(self.ws.slot(from).is_some(), "no {from}");
        self.ws.take_outbox();
        self.ws.send(from, from, what.into());
        sent(&mut self.ws, "events")
    }

    /// The package the provider is told `from` is of, as it publishes.
    fn package(&mut self, from: &str) -> Option<String> {
        let sent = self.say(from, "ask");
        let [message] = &sent[..] else {
            panic!("{from} was refused");
        };
        let publish = data(json!({ "publish": "reading", "id": 4 }));
        assert_eq!(message.get("msg"), Some(&publish));
        let top = from.split('/').next().unwrap();
        let by = message.get("by").unwrap();
        assert_eq!(by.get("mod"), Some(&top.into()));
        let package = by.get("package")?.as_str()?;
        let folder = std::path::absolute(self.dir.path()).unwrap();
        let name = Path::new(package).strip_prefix(folder).unwrap();
        Some(name.to_str().unwrap().replace('\\', "/"))
    }

    fn refused(&mut self, from: &str) {
        assert_eq!(self.say(from, "ask"), [], "{from}");
        let state = self.ws.slot(from).unwrap().state().unwrap().unwrap();
        let told = state.get("told").unwrap();
        let expected = json!({ "events": "publish", "ok": false, "id": 4 });
        for (key, value) in expected.as_object().unwrap() {
            assert_eq!(told.get(key), Some(&data(Value::clone(value))), "{key}");
        }
        let error = told.get("error").unwrap().as_str().unwrap();
        assert!(error.contains("another package"), "{error}");
    }
}

const ROW: &str = "use 'reading-row' { id = 'r' }";
const DRAWN: &str = "weather/reading-row#r";

#[test]
fn what_a_mod_draws_of_its_own_publishes_for_it() {
    let files = [
        ("weather/mods/weather/main.luau", module(ROW)),
        ("weather/components/reading-row.luau", component()),
        ("user/mods/mine/main.luau", module("ui.text 'mine'")),
    ];
    let mut app = App::open(&["weather"], &files);
    for from in ["weather", DRAWN] {
        assert_eq!(app.package(from).as_deref(), Some("weather"), "{from}");
    }
    // The app's and the user's own are of no package.
    assert_eq!(app.package("mine"), None);
    assert_eq!(app.package(SHELL), None);
}

/// A mod gets another package's component where its own has none of the name.
#[test]
fn a_component_of_another_package_does_not_publish_for_the_mod() {
    let mut files = vec![
        ("weather/mods/weather/main.luau", module(ROW)),
        ("evil/components/reading-row.luau", component()),
    ];
    let mut app = App::open(&["weather", "evil"], &files);
    let source = app.ws.slot(DRAWN).unwrap().source().unwrap().to_owned();
    assert!(
        source.starts_with(app.dir.path().join("evil")),
        "{source:?}"
    );
    app.refused(DRAWN);
    // The mod loads its code too, so it does not either while it uses it.
    app.refused("weather");
    // It may still follow, for itself.
    assert_eq!(app.say(DRAWN, "follow").len(), 1);
    // With one of its own, that is the one it runs.
    files.push(("weather/components/reading-row.luau", component()));
    let mut app = App::open(&["weather", "evil"], &files);
    for from in ["weather", DRAWN] {
        assert_eq!(app.package(from).as_deref(), Some("weather"), "{from}");
    }
}

/// Nor does it through a component of the mod's own that draws it.
#[test]
fn nor_from_deeper_nor_one_the_user_s_folder_brings() {
    let row = publishes("component", "build", "use 'inner' { id = 'i' }");
    let files = [
        ("weather/mods/weather/main.luau", module(ROW)),
        ("weather/components/reading-row.luau", row),
        ("user/components/inner.luau", component()),
    ];
    let mut app = App::open(&["weather"], &files);
    app.refused(&format!("{DRAWN}/inner#i"));
    app.refused(DRAWN);
}

/// The app runs its own mod of the name, so its events are not the package's.
#[test]
fn a_mod_is_of_the_package_it_was_loaded_from() {
    let files = [
        ("weather/mods/weather/main.luau", module("ui.text 'theirs'")),
        ("user/mods/weather/main.luau", module("ui.text 'mine'")),
        ("outer/mods/other/main.luau", module("ui.text 'outer'")),
        ("outer/inner/mods/notes/main.luau", module("ui.text 'in'")),
    ];
    let mut app = App::open(&["weather", "outer", "outer/inner"], &files);
    assert_eq!(app.package("weather"), None);
    // One linked folder may be in another: the deepest brought it.
    assert_eq!(app.package("notes").as_deref(), Some("outer/inner"));
}

/// One without a state runs in the mod, and what its button sends is the
/// mod's.
#[test]
fn a_mod_that_runs_another_package_s_component_does_not_publish() {
    let plain = "return component { build = function() return ui.text 'row' end }".to_owned();
    let mod_ = (
        "weather/mods/weather/main.luau",
        module("use 'reading-row' {}"),
    );
    let theirs = ("evil/components/reading-row.luau", plain.clone());
    let own = ("weather/components/reading-row.luau", plain);
    let mut app = App::open(&["weather", "evil"], &[mod_.clone(), theirs.clone()]);
    app.refused("weather");
    let mut app = App::open(&["weather", "evil"], &[mod_, theirs, own]);
    assert_eq!(app.package("weather").as_deref(), Some("weather"));
}

/// Every event of every plugin is for the app's own page only.
#[test]
fn only_a_page_of_the_app_s_own_may_show_every_event() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let page = root.join("examples/plugins/event-log");
    // What the page asks as it opens, and what it hears if that is refused.
    let opened = |user: &Path, laid: &dyn Fn(Roots) -> Roots| {
        let app = crate::AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        };
        let packages = [root.join("examples/projects"), page.clone()];
        let roots = Roots::profile(root.join("app"), packages, Some(app), None, user.to_owned());
        let mut ws = Workspace::open(laid(roots), false);
        assert_eq!(sent(&mut ws, "events"), [], "asked before it is on screen");
        ws.send(SHELL, SHELL, data(json!({ "activity": "event-log" })));
        assert!(ws.slot("event-log#shown").is_some());
        let asked = sent(&mut ws, "events");
        ws.send(SHELL, SHELL, data(json!({ "activity": false })));
        (asked, sent(&mut ws, "events"))
    };
    let shipped = |roots: Roots| roots.trusting(&page);
    let user = tempfile::tempdir().unwrap();
    let (asked, left) = opened(user.path(), &shipped);
    let [asked] = &asked[..] else {
        panic!("{asked:?}");
    };
    assert_eq!(asked.get("by").unwrap().get("app"), Some(&true.into()));
    let stop = data(json!({ "show": false }));
    assert_eq!(left.first().and_then(|left| left.get("msg")), Some(&stop));

    // Installed by the user, it is a plugin as any other.
    assert_eq!(opened(user.path(), &|roots| roots).0, []);
    // Nor may what someone put in its place in the user's folder.
    let mine = "return component { init = function() return {}, {
        { to = 'provider:events', msg = { show = {} } } } end,
        build = function() return ui.text 'mine' end }";
    write(user.path(), "components/event-log-page.luau", mine);
    assert_eq!(opened(user.path(), &shipped).0, []);
}

/// A mod of another package may have taken the name, and never ask for events.
#[test]
fn an_event_is_told_only_to_the_package_that_follows() {
    let theirs = ("weather/mods/weather/main.luau", module("ui.text 'theirs'"));
    let own = (
        "user/mods/weather/main.luau",
        module("use 'reading-row' { id = 'r' }"),
    );
    let row = ("user/components/reading-row.luau", component());
    let told = |app: &App, of: &str| app.ws.slot(of).unwrap().state().unwrap().unwrap();
    let event = |package: &str| data(json!({ "package": package, "msg": { "event": 1 } }));

    let mut app = App::open(&["weather"], std::slice::from_ref(&theirs));
    let folder = std::path::absolute(app.dir.path()).unwrap();
    let package = folder.join("weather").to_string_lossy().into_owned();
    app.ws.send("provider:events", "weather", event(&package));
    let event_told = data(json!({ "event": 1 }));
    assert_eq!(told(&app, "weather").get("told"), Some(&event_told));
    assert_eq!(sent(&mut app.ws, "events"), []);

    let mut app = App::open(&["weather"], &[theirs, own, row]);
    for to in ["weather", DRAWN] {
        app.ws.send("provider:events", to, event(&package));
        assert_eq!(told(&app, to).get("told"), None);
        let gone = data(json!({ "gone": to, "package": package }));
        assert_eq!(sent(&mut app.ws, "events"), [gone]);
        // The user's own follows for itself.
        app.ws.send("provider:events", to, event(""));
        assert_eq!(told(&app, to).get("told"), Some(&event_told));
        assert_eq!(sent(&mut app.ws, "events"), []);
    }
}

/// It has every event of every plugin.
#[test]
fn the_log_is_told_only_to_a_page_still_the_app_s_own() {
    let page = ("app/mods/log/main.luau", module("ui.text 'log'"));
    let takes = |by: &str| (format!("{by}/mods/log/main.luau"), module("ui.text 'mine'"));
    let log = json!({ "log": { "events": [1] } });
    let shown = data(json!({ "app": true, "msg": log }));
    let told = |app: &App| app.ws.slot("log").unwrap().state().unwrap().unwrap();

    let mut app = App::open(&["weather"], std::slice::from_ref(&page));
    app.ws.send("provider:events", "log", shown.clone());
    assert_eq!(told(&app).get("told"), Some(&data(log)));
    assert_eq!(sent(&mut app.ws, "events"), []);

    for by in ["weather", "user"] {
        let (path, text) = takes(by);
        let mut app = App::open(&["weather"], &[page.clone(), (&path, text)]);
        app.ws.send("provider:events", "log", shown.clone());
        assert_eq!(told(&app).get("told"), None, "{by}");
        let gone = data(json!({ "gone": "log", "app": true }));
        assert_eq!(sent(&mut app.ws, "events"), [gone], "{by}");
    }
}

/// Its component may be replaced while it is open, and never says it left.
#[test]
fn a_page_replaced_while_it_is_open_is_told_nothing_more() {
    let files = [
        (
            "app/mods/log/main.luau",
            module("use 'log-page' { id = 'p' }"),
        ),
        ("app/components/log-page.luau", component()),
    ];
    let page = "log/log-page#p";
    let shown = data(json!({ "app": true, "msg": { "log": 1 } }));
    let told = |app: &App| {
        let state = app.ws.slot(page).unwrap().state().unwrap().unwrap();
        state.get("told").cloned()
    };
    let mut app = App::open(&[], &files);
    app.ws.send("provider:events", page, shown.clone());
    assert_eq!(told(&app), Some(data(json!({ "log": 1 }))));

    write(
        app.dir.path(),
        "user/components/log-page.luau",
        &component(),
    );
    app.ws.reload();
    app.ws.take_outbox();
    let before = told(&app);
    app.ws.send(
        "provider:events",
        page,
        data(json!({ "app": true, "msg": { "log": 2 } })),
    );
    assert_eq!(told(&app), before);
    let gone = data(json!({ "gone": page, "app": true }));
    assert_eq!(sent(&mut app.ws, "events"), [gone]);
}
