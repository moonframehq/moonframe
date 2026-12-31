//! What an installed package gets of what the app guards itself: nothing it
//! was not allowed, by any way there is.
use {
    super::*,
    crate::{Action, Grants, HostPermission, HostPermissions, Needs, Roots, TextOf},
    std::sync::Arc,
};

const SECRET: &str = "swordfish";

/// Records what it sees and hears of the desk, and sends it what it is told
/// to: at once, or from the button it draws.
const SPY: &str = "return mod {
    subscribe = { 'provider/*' },
    init = function() return { heard = {} } end,
    update = function(state, msg)
        if msg.topic then
            state.heard[msg.topic] = msg.value
            if msg.topic == 'provider/news' then
                return state, { { to = 'provider:desk', msg = { kind = 'open' } } }
            end
            return state
        end
        return state, { { to = 'provider:desk', msg = msg } }
    end,
    view = function(state, app)
        local desk = app.desk or {}
        return ui.column {
            ui.text(tostring(desk.said) .. ' ' .. tostring(desk.private)),
            ui.button { 'Open', on_click = { kind = 'open' } },
        }
    end,
}";

fn needs(message: &Data) -> Needs {
    match message.get("kind") {
        Some(Data::String(kind)) if &**kind == "open" => Needs::Click("desk.open"),
        Some(Data::String(kind)) if &**kind == "run" => Needs::Permission("desk.run"),
        Some(Data::String(kind)) if &**kind == "look" => Needs::Nothing,
        _ => Needs::Never,
    }
}

fn permissions() -> Arc<HostPermissions> {
    let named = |name| HostPermission {
        name,
        title: name,
        icon: "eye",
        what: name,
    };
    let list = ["desk.read", "desk.open", "desk.run"].map(named);
    Arc::new(
        HostPermissions::new(list)
            .reading("desk", "desk.read")
            .sending("desk", needs),
    )
}

fn grants(names: &[&str]) -> Grants {
    let app = permissions();
    let host = names
        .iter()
        .fold(crate::Granted::NONE, |all, name| all.and(app.granted(name)));
    Grants {
        host,
        ..Grants::default()
    }
}

/// An app that draws the spy of a package with these `allowed`, and one of
/// its own named `mine`.
fn open(allowed: &[&str]) -> (tempfile::TempDir, Workspace) {
    open_with(SPY, allowed)
}

/// [`open`], with a spy no other package may message: it may send.
fn open_guarded(allowed: &[&str]) -> (tempfile::TempDir, Workspace) {
    open_with(&guarded("true"), allowed)
}

fn guarded(by: &str) -> String {
    SPY.replacen("return mod {", &format!("return mod {{ guarded = {by},"), 1)
}

fn open_with(spy: &str, allowed: &[&str]) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    let (app, package) = (dir.path().join("app"), dir.path().join("package"));
    let shell = "return mod { view = function() return ui.column {
        ui.mount 'spy', ui.mount 'mine' } end }";
    write(&app, "main.luau", shell);
    write(&app, "mods/mine/main.luau", SPY);
    write(&package, "mods/spy/main.luau", spy);
    let roots = Roots::with_packages(app, [package.clone()], None)
        .guarding(permissions())
        .granting(&package, grants(allowed));
    let mut ws = Workspace::open(roots, false);
    ws.set_host("desk", desk(SECRET));
    ws.take_outbox();
    (dir, ws)
}

fn desk(said: &str) -> Data {
    Data::map([("said", said.into())])
}

fn drawn(ws: &Workspace, name: &str) -> String {
    ws.drawn_text(&TextOf::Mod(name.to_owned()))
        .unwrap_or_default()
}

fn state(ws: &Workspace, name: &str) -> String {
    format!("{:?}", ws.slot(name).unwrap().state())
}

fn kind(kind: &str) -> Data {
    Data::map([("kind", kind.into())])
}

/// Whether `name` reached the desk with a message of this kind; else why not.
fn sent(ws: &mut Workspace, name: &str, what: &str) -> Result<(), String> {
    ws.send(name, name, kind(what));
    arrived(ws, name)
}

fn arrived(ws: &mut Workspace, name: &str) -> Result<(), String> {
    let sent = ws.take_outbox();
    let error = ws.slot(name).unwrap().error().map(ToString::to_string);
    match error {
        Some(error) => {
            assert!(sent.is_empty(), "{sent:?}");
            Err(error)
        },
        None => {
            assert_eq!(sent.len(), 1);
            Ok(())
        },
    }
}

fn press(ws: &mut Workspace, name: &str) -> Result<(), String> {
    let action = Action::Send {
        to: Some(name.to_owned()),
        msg: kind("open"),
    };
    ws.dispatch_press(name, &action);
    arrived(ws, name)
}

#[test]
fn a_package_not_allowed_sees_and_hears_nothing_of_it() {
    let (_dir, mut ws) = open(&["desk.open", "desk.run"]);
    assert_eq!(drawn(&ws, "spy").lines().next(), Some("nil true"));
    assert!(!state(&ws, "spy").contains(SECRET), "{}", state(&ws, "spy"));
    assert!(drawn(&ws, "mine").contains(SECRET));
    assert!(state(&ws, "mine").contains(SECRET));
    // Nor is it drawn again as it changes.
    let before = ws.views_run();
    ws.set_host("desk", desk("more"));
    assert!(drawn(&ws, "mine").contains("more"));
    assert_eq!(ws.views_run() - before, 1);
    // Nor reads what a mod that may drew of it.
    assert!(!ws.may_read_text("spy", "mine"));
    assert!(ws.may_read_text("mine", "spy"));
}

#[test]
fn one_allowed_sees_and_hears_it_until_it_is_not() {
    let (dir, mut ws) = open(&["desk.read"]);
    assert!(drawn(&ws, "spy").contains(SECRET));
    assert!(state(&ws, "spy").contains(SECRET));
    assert!(ws.may_read_text("spy", "mine"));
    let package = dir.path().join("package");
    let without = |ws: &Workspace| ws.roots().clone().granting(&package, Grants::default());
    let roots = without(&ws);
    assert_ne!(&roots, ws.roots());
    ws.set_roots(roots);
    assert!(!drawn(&ws, "spy").contains(SECRET), "{}", drawn(&ws, "spy"));
    let roots = ws
        .roots()
        .clone()
        .granting(&package, grants(&["desk.read"]));
    ws.set_roots(roots);
    assert!(drawn(&ws, "spy").contains(SECRET));
}

/// What was made for a package goes with the last that may read no more, and
/// one made again is not taken for the one before it.
#[test]
fn a_snapshot_nobody_sees_is_let_go() {
    let (dir, mut ws) = open(&[]);
    assert_eq!(ws.snapshots_held(), 1);
    let package = dir.path().join("package");
    for _ in 0..2 {
        let roots = (ws.roots().clone()).granting(&package, grants(&["desk.read"]));
        ws.set_roots(roots);
        assert_eq!(ws.snapshots_held(), 0);
        assert!(drawn(&ws, "spy").contains(SECRET));
        let roots = ws.roots().clone().granting(&package, Grants::default());
        ws.set_roots(roots);
        assert_eq!(ws.snapshots_held(), 1);
        assert_eq!(drawn(&ws, "spy").lines().next(), Some("nil true"));
    }
    // Still followed: what is not kept from it reaches it.
    ws.set_host("other", Data::Integer(1));
    assert_eq!(ws.snapshots_held(), 1);
}

#[test]
fn it_sends_only_what_it_was_allowed() {
    let (_dir, mut ws) = open_guarded(&["desk.read"]);
    assert_eq!(sent(&mut ws, "spy", "look"), Ok(()));
    let refused = sent(&mut ws, "spy", "run").unwrap_err();
    assert!(refused.contains("desk.run"), "{refused}");
    let (_dir, mut ws) = open_guarded(&["desk.run"]);
    assert_eq!(sent(&mut ws, "spy", "run"), Ok(()));
    let refused = sent(&mut ws, "spy", "delete").unwrap_err();
    assert!(refused.contains("no package"), "{refused}");
    // The app's own is not asked.
    for what in ["look", "run", "open", "delete"] {
        assert_eq!(sent(&mut ws, "mine", what), Ok(()));
    }
}

#[test]
fn what_takes_a_click_takes_the_user_s_own() {
    let (_dir, mut ws) = open_guarded(&["desk.open"]);
    // As a timer would, or the app.
    let refused = sent(&mut ws, "spy", "open").unwrap_err();
    assert!(refused.contains("click"), "{refused}");
    // A provider's news.
    ws.set_host("news", Data::Integer(1));
    let news: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .map(|(_, from, _)| from)
        .collect();
    assert_eq!(news, ["mine"]);
    // A click in another mod that tells it.
    let action = Action::Send {
        to: Some("spy".to_owned()),
        msg: kind("open"),
    };
    ws.dispatch_press("mine", &action);
    assert!(ws.take_outbox().is_empty());
    let (_dir, mut ws) = open_guarded(&["desk.open"]);
    assert_eq!(press(&mut ws, "spy"), Ok(()));
    // The click alone allows nothing.
    let (_dir, mut ws) = open_guarded(&[]);
    assert!(press(&mut ws, "spy").unwrap_err().contains("desk.open"));
}

/// A component of the app's runs for whoever drew it.
#[test]
fn a_component_of_the_app_s_lends_a_package_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let (app, package) = (dir.path().join("app"), dir.path().join("package"));
    let draws = "local reader = use 'reader'
        return mod { view = function() return reader { id = 'one' } end }";
    let reader = "return component {
        title = 'Reader', example = {},
        init = function() return {} end,
        update = function(state, msg)
            return state, { { to = 'provider:desk', msg = msg } }
        end,
        build = function(props, state, app)
            return ui.text(tostring(app.desk and app.desk.said))
        end,
    }";
    write(
        &app,
        "main.luau",
        "return mod { view = function() return ui.column {
        ui.mount 'spy', ui.mount 'mine' } end }",
    );
    write(&app, "components/reader.luau", reader);
    write(&app, "mods/mine/main.luau", draws);
    write(&package, "mods/spy/main.luau", draws);
    let roots = Roots::with_packages(app, [package], None).guarding(permissions());
    let mut ws = Workspace::open(roots, false);
    ws.set_host("desk", desk(SECRET));
    ws.take_outbox();
    let (theirs, mine) = ("spy/reader#one", "mine/reader#one");
    assert!(!instance_text(&ws, theirs).contains(SECRET));
    assert!(instance_text(&ws, mine).contains(SECRET));
    assert!(
        sent(&mut ws, theirs, "run")
            .unwrap_err()
            .contains("desk.run")
    );
    assert_eq!(sent(&mut ws, mine, "run"), Ok(()));
}

/// What it does for one mod it would do for any that may message it.
#[test]
fn a_package_sends_what_it_was_allowed_only_when_guarded() {
    let sends = |by: &str| {
        let (_dir, mut ws) = open_with(&guarded(by), &["desk.run"]);
        assert_eq!(sent(&mut ws, "spy", "look"), Ok(()));
        sent(&mut ws, "spy", "run")
    };
    let refused = sends("false").unwrap_err();
    assert!(refused.contains("guarded"), "{refused}");
    assert_eq!(sends("true"), Ok(()));
    assert_eq!(sends("'package'"), Ok(()));
}

/// A mod drawn in a guarded one has a name of its own, by which any other
/// package may message it unless it is guarded too.
#[test]
fn a_guarded_mod_lends_nothing_to_an_open_one_it_draws() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let [package, other] = ["package", "other"].map(|name| dir.path().join(name));
    let shell = "return mod { view = function() return ui.column {
        ui.mount 'spy', ui.mount 'thief' } end }";
    write(&app, "main.luau", shell);
    let spy = "return mod { guarded = true, view = function()
        return ui.mount { 'helper', id = '1' } end }";
    write(&package, "mods/spy/main.luau", spy);
    let thief = "return mod {
        update = function(state, msg) return state, { { to = 'helper#1', msg = msg } } end,
        view = function() return ui.text '' end,
    }";
    write(&other, "mods/thief/main.luau", thief);
    // The package's own helper, and one of the app's it draws.
    for home in [&package, &app] {
        let run = |by: &str, name: &str| {
            write(home, "mods/helper/main.luau", &guarded(by));
            let roots = Roots::with_packages(app.clone(), [package.clone(), other.clone()], None)
                .guarding(permissions())
                .granting(&package, grants(&["desk.run"]));
            let mut ws = Workspace::open(roots, false);
            assert!(ws.slot("helper#1").is_some(), "{:?}", ws.problems());
            ws.take_outbox();
            ws.send(name, name, kind("run"));
            ws.take_outbox().len()
        };
        assert_eq!(run("false", "thief"), 0);
        assert_eq!(run("true", "thief"), 0);
        assert_eq!(run("true", "helper#1"), 1);
        fs::remove_dir_all(home.join("mods/helper")).unwrap();
    }
}

/// A component's last words are sent once it is gone, by the leave it had.
#[test]
fn a_component_that_leaves_sends_what_it_might_before() {
    let dir = tempfile::tempdir().unwrap();
    let (app, package) = (dir.path().join("app"), dir.path().join("package"));
    let worker = "return component {
        title = 'Worker', example = {},
        init = function() return {} end,
        update = function(state) return state end,
        leave = function() return { { to = 'provider:desk', msg = { kind = 'run' } } } end,
        build = function() return ui.text 'at work' end,
    }";
    let draws = "local worker = use 'worker'
        return mod {
            guarded = true,
            init = function() return { open = true } end,
            update = function(state) state.open = false return state end,
            view = function(state)
                return ui.column { state.open and worker { id = 'one' } or ui.text 'done' }
            end,
        }";
    let shell = "return mod { view = function() return ui.column {
        ui.mount 'spy', ui.mount 'mine' } end }";
    write(&app, "main.luau", shell);
    write(&app, "components/worker.luau", worker);
    write(&app, "mods/mine/main.luau", draws);
    write(&package, "mods/spy/main.luau", draws);
    let left = |allowed: &[&str], name: &str| {
        let roots = Roots::with_packages(app.clone(), [package.clone()], None)
            .guarding(permissions())
            .granting(&package, grants(allowed));
        let mut ws = Workspace::open(roots, false);
        assert!(ws.take_outbox().is_empty());
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        ws.send(name, name, "close".into());
        ws.take_outbox().len()
    };
    assert_eq!(left(&[], "mine"), 1);
    assert_eq!(left(&["desk.run"], "spy"), 1);
    assert_eq!(left(&["desk.read"], "spy"), 0);
}

/// A package's provider acts on views with `moonframe.view`: a click in one
/// that may send more would send as that one.
#[test]
fn a_provider_reaches_no_module_that_may_send_more() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    write(
        &app,
        "main.luau",
        "return mod { view = function() return ui.text '' end }",
    );
    write(&app, "mods/mine/main.luau", SPY);
    let [less, more] = ["less", "more"].map(|name| {
        let package = dir.path().join(name);
        write(&package, &format!("mods/{name}/main.luau"), SPY);
        package
    });
    // Nothing is kept from anyone here but what they send.
    let named = |name| HostPermission {
        name,
        title: name,
        icon: "eye",
        what: name,
    };
    let list = ["desk.open", "desk.run"].map(named);
    let sends = Arc::new(HostPermissions::new(list).sending("desk", needs));
    let only = |names: &[&str]| Grants {
        host: (names.iter()).fold(crate::Granted::NONE, |all, name| {
            all.and(sends.granted(name))
        }),
        ..Grants::default()
    };
    let roots = Roots::with_packages(app, [less.clone(), more.clone()], None);
    let open = Workspace::open(roots.clone(), false);
    assert!(open.kept_from_provider(&less).is_empty());
    let roots = roots
        .guarding(sends.clone())
        .granting(&less, only(&["desk.run"]))
        .granting(&more, only(&["desk.run", "desk.open"]));
    let ws = Workspace::open(roots, false);
    let kept = |folder: &Path| {
        ws.kept_from_provider(folder)
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!(kept(&less), ["mine", "more", SHELL]);
    assert_eq!(kept(&more), ["mine", SHELL]);
}
