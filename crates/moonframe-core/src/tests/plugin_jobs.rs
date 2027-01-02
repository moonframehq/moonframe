//! Who may ask `provider:jobs`, and for whom: the app says so at every
//! message, by what the user allows then (`workspace/jobs.rs`).
use {
    super::{
        plugin_packages::{data, host, sent, state},
        *,
    },
    crate::{AppLayer, Grants, Roots, SHELL},
    serde_json::json,
};

const JOBS: Grants = Grants {
    read_chats: false,
    suggest: false,
    tools: false,
    brief: false,
    start_chats: false,
    keep_chats: false,
    poke_chats: false,
    jobs: true,
    pages: false,
    trail: false,
    host: crate::Granted::NONE,
};

/// Asks for a job when told to, and keeps what it is answered.
const ASKS: &str = "return mod {
    init = function() return {} end,
    update = function(state, msg)
        if msg == 'ask' then
            return state, { { to = 'provider:jobs', msg = { schedule = 'sync', every = 3600, id = 4 } } }
        end
        state.told = msg
        return state
    end,
    view = function() return ui.text 'here' end,
}";

struct Parts {
    dir: tempfile::TempDir,
    ws: Workspace,
}

impl Parts {
    /// An app with the provider, the plugins `one` and `two`, allowed `jobs`
    /// or not, and `mine` in the user's own folder.
    fn open(one: Grants, two: Grants, mine: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        write(
            path,
            "app/providers/jobs/provider.toml",
            "kind = \"native\"\n",
        );
        write(path, "app/main.luau", ASKS);
        write(path, "one/mods/one/main.luau", ASKS);
        write(path, "two/mods/two/main.luau", ASKS);
        for (file, text) in mine {
            write(&path.join("user"), file, text);
        }
        let roots = Roots::with_packages(
            path.join("app"),
            [path.join("one"), path.join("two")],
            Some(path.join("user")),
        )
        .granting(&path.join("one"), one)
        .granting(&path.join("two"), two);
        let ws = Workspace::open(roots, false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        Self { dir, ws }
    }

    /// What the provider gets as `from` asks.
    fn ask(&mut self, from: &str) -> Vec<Data> {
        self.ws.take_outbox();
        self.ws.send(from, from, "ask".into());
        sent(&mut self.ws, "jobs")
    }

    /// Why the app refused `from`.
    fn refused(&mut self, from: &str) -> String {
        assert_eq!(self.ask(from), []);
        let state = self.ws.slot(from).unwrap().state().unwrap().unwrap();
        let told = state.get("told").unwrap();
        assert_eq!(told.get("jobs"), Some(&"schedule".into()));
        assert_eq!(told.get("id"), Some(&Data::Integer(4)));
        assert_eq!(told.get("ok"), Some(&false.into()));
        format!("{:?}", told.get("error").unwrap())
    }

    /// What tells the plugin in the folder `name` from others.
    fn package(&self, name: &str) -> String {
        self.dir.path().join(name).to_string_lossy().into_owned()
    }

    fn asked(&self, plugin: &str) -> Data {
        asked(&self.package(plugin), plugin)
    }

    fn roster(&self, plugins: &[&str]) -> Data {
        let packages: Vec<_> = plugins.iter().map(|name| self.package(name)).collect();
        roster(&packages)
    }

    /// The run `n` of the plugin in the folder `plugin`, as the provider sends
    /// it to `to`.
    fn run(&mut self, plugin: &str, to: &str, n: i64) {
        let msg = json!({ "plugin": self.package(plugin), "msg": { "job": n } });
        self.ws.send("provider:jobs", to, data(msg));
    }

    /// The last run `mod` heard of.
    fn ran(&self, module: &str) -> Option<i64> {
        let state = self.ws.slot(module)?.state()?.unwrap();
        state.get("told")?.get("job")?.as_i64()
    }

    fn allow(&mut self, plugin: &str, grants: Grants) {
        let folder = self.dir.path().join(plugin);
        let roots = self.ws.roots().clone().granting(&folder, grants);
        self.ws.set_roots(roots);
    }
}

fn asked(package: &str, module: &str) -> Data {
    data(json!({
        "by": { "plugin": package, "mod": module },
        "msg": { "schedule": "sync", "every": 3600, "id": 4 },
    }))
}

fn roster(packages: &[String]) -> Data {
    data(json!({ "plugins": packages }))
}

#[test]
fn a_plugin_allowed_jobs_is_named_by_the_app() {
    let mut app = Parts::open(JOBS, JOBS, &[]);
    assert_eq!(sent(&mut app.ws, "jobs"), [app.roster(&["one", "two"])]);
    assert_eq!(app.ask("one"), [app.asked("one")]);
    assert_eq!(app.ask("two"), [app.asked("two")]);
}

#[test]
fn one_not_allowed_or_no_longer_is_refused_at_each_message() {
    let mut app = Parts::open(JOBS, Grants::default(), &[]);
    assert_eq!(sent(&mut app.ws, "jobs"), [app.roster(&["one"])]);
    assert!(app.refused("two").contains("did not allow"));

    app.allow("one", Grants::default());
    assert_eq!(sent(&mut app.ws, "jobs"), [app.roster(&[])]);
    assert!(app.refused("one").contains("did not allow"));
    // Allowed other things, it still has none.
    app.allow("one", Grants {
        read_chats: true,
        ..Grants::default()
    });
    assert!(app.refused("one").contains("did not allow"));

    app.allow("one", JOBS);
    assert_eq!(sent(&mut app.ws, "jobs"), [app.roster(&["one"])]);
    assert_eq!(app.ask("one"), [app.asked("one")]);
}

/// A message would start the provider for nothing.
#[test]
fn without_a_plugin_allowed_jobs_nothing_is_said() {
    let mut app = Parts::open(Grants::default(), Grants::default(), &[]);
    assert_eq!(sent(&mut app.ws, "jobs"), []);
    app.ws.reload();
    assert_eq!(sent(&mut app.ws, "jobs"), []);
}

/// One the app requires was never asked about: it declares `jobs`, or has none.
#[test]
fn a_package_of_the_app_has_none_unasked() {
    let mut app = Parts::open(JOBS, JOBS, &[]);
    app.ws.take_outbox();
    let folder = app.dir.path().join("one");
    let roots = app.ws.roots().clone().trusting(&folder);
    app.ws.set_roots(roots);
    assert_eq!(sent(&mut app.ws, "jobs"), [app.roster(&["two"])]);
    assert!(app.refused("one").contains("did not allow"));
}

#[test]
fn a_plugin_that_is_removed_leaves_the_roster() {
    let mut app = Parts::open(JOBS, JOBS, &[]);
    app.ws.take_outbox();
    let path = app.dir.path().to_owned();
    let without = Roots::with_packages(
        path.join("app"),
        [path.join("two")],
        Some(path.join("user")),
    );
    app.ws.set_roots(without.granting(&path.join("two"), JOBS));
    assert_eq!(sent(&mut app.ws, "jobs"), [app.roster(&["two"])]);
}

/// What an agent writes goes to the user's folder. It is no plugin, and what
/// it takes the place of lends it nothing.
#[test]
fn what_an_agent_wrote_has_no_jobs() {
    let mut app = Parts::open(JOBS, JOBS, &[
        ("mods/window-1/main.luau", ASKS),
        ("mods/two/main.luau", ASKS),
    ]);
    assert!(app.refused("window-1").contains("only an installed plugin"));
    assert!(app.refused("two").contains("only an installed plugin"));
    assert_eq!(app.ask("one"), [app.asked("one")]);
}

/// Nor does a plugin's mod it shows, which it could have act for it.
#[test]
fn a_plugin_s_mod_in_an_agent_s_window_has_no_jobs() {
    let shows = |what: &str| ASKS.replace("ui.text 'here'", &format!("ui.mount {{ {what} }}"));
    let mut app = Parts::open(JOBS, JOBS, &[
        ("main.luau", &shows("'window-2', id = 'w'")),
        ("mods/window-2/main.luau", &shows("'one', id = 'g'")),
    ]);
    assert!(app.refused("one#g").contains("only an installed plugin"));
}

/// Nor does a component it wrote, which runs in the plugin's own mod.
#[test]
fn a_plugin_s_mod_that_runs_an_agent_s_component_has_no_jobs() {
    let row = "return component { build = function() return ui.text 'row' end }";
    let mut app = Parts::open(JOBS, JOBS, &[]);
    let drawn = ASKS.replace("ui.text 'here'", "use 'row' {}");
    write(app.dir.path(), "one/mods/one/main.luau", &drawn);
    write(app.dir.path(), "one/components/row.luau", row);
    app.ws.reload();
    assert_eq!(app.ask("one"), [app.asked("one")]);
    write(app.dir.path(), "user/components/row.luau", row);
    app.ws.reload();
    assert!(app.refused("one").contains("only an installed plugin"));
}

/// Nor does it ask as the app, in one of the app's modules.
#[test]
fn an_app_s_module_that_runs_an_agent_s_component_does_not_ask_as_the_app() {
    let row = "return component { build = function() return ui.text 'row' end }";
    let mut app = Parts::open(JOBS, JOBS, &[]);
    let drawn = ASKS.replace("ui.text 'here'", "use 'row' {}");
    write(app.dir.path(), "app/main.luau", &drawn);
    write(app.dir.path(), "app/components/row.luau", row);
    app.ws.reload();
    assert_eq!(app.ask(SHELL).len(), 1);
    write(app.dir.path(), "user/components/row.luau", row);
    app.ws.reload();
    assert!(app.refused(SHELL).contains("only an installed plugin"));
}

/// A mod that fails to load anew goes on with the code it had, and is judged
/// by that, whatever is in its place by now.
#[test]
fn a_component_that_still_runs_counts_after_its_file_is_gone() {
    let row = "return component { build = function() return ui.text 'row' end }";
    let mut app = Parts::open(JOBS, JOBS, &[("components/row.luau", row)]);
    let drawn = ASKS.replace("ui.text 'here'", "use 'row' {}");
    write(app.dir.path(), "one/mods/one/main.luau", &drawn);
    write(app.dir.path(), "one/components/row.luau", row);
    app.ws.reload();
    app.refused("one");
    fs::remove_file(app.dir.path().join("user/components/row.luau")).unwrap();
    write(app.dir.path(), "one/mods/one/main.luau", "return nonsense(");
    app.ws.reload();
    assert!(app.ws.slot("one").unwrap().error().is_some());
    app.refused("one");
    write(app.dir.path(), "one/mods/one/main.luau", &drawn);
    app.ws.reload();
    assert_eq!(app.ask("one"), [app.asked("one")]);
}

/// Shown by the app itself, a mod's copy asks as the mod.
#[test]
fn a_plugin_s_mod_the_app_shows_has_them() {
    let mut app = Parts::open(JOBS, JOBS, &[]);
    let shell = ASKS.replace("ui.text 'here'", "ui.mount { 'one', id = 'g' }");
    write(app.dir.path(), "app/main.luau", &shell);
    app.ws.reload();
    assert_eq!(app.ask("one#g"), [app.asked("one")]);
}

/// The app's own mods are told apart: the page that shows jobs is one.
#[test]
fn the_app_s_own_mods_are_passed_on_as_such() {
    let mut app = Parts::open(JOBS, JOBS, &[]);
    let msg = json!({ "schedule": "sync", "every": 3600, "id": 4 });
    let passed = data(json!({ "app": true, "msg": msg }));
    assert_eq!(app.ask(SHELL), [passed]);
}

/// Two plugins of one name are told apart by where they are, and what is in the
/// user's folder by where it is there.
#[test]
fn a_plugin_is_its_package_not_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let own = path.join("user");
    let ada = own.join("packages/github.com/ada/sync");
    let bob = own.join("packages/github.com/bob/sync");
    write(
        path,
        "app/providers/jobs/provider.toml",
        "kind = \"native\"\n",
    );
    write(path, "app/main.luau", ASKS);
    for folder in [&ada, &bob] {
        write(folder, "mods/sync/main.luau", ASKS);
    }
    for (folder, id) in [
        (&ada, "packages/github.com/ada/sync"),
        (&bob, "packages/github.com/bob/sync"),
    ] {
        let roots = Roots::with_packages(path.join("app"), [folder.clone()], Some(own.clone()));
        let mut ws = Workspace::open(roots.granting(folder, JOBS), false);
        assert_eq!(sent(&mut ws, "jobs"), [roster(&[id.to_owned()])]);
        ws.send("sync", "sync", "ask".into());
        assert_eq!(sent(&mut ws, "jobs"), [asked(id, "sync")]);
    }
}

#[test]
fn a_run_goes_to_its_plugin_s_mod_or_the_copy_that_asked() {
    let mut app = Parts::open(JOBS, JOBS, &[]);
    let shell = ASKS.replace("ui.text 'here'", "ui.mount { 'one', id = 'g' }");
    write(app.dir.path(), "app/main.luau", &shell);
    app.ws.reload();
    app.run("one", "one#g", 1);
    assert_eq!((app.ran("one#g"), app.ran("one")), (Some(1), None));
    // That copy is no longer drawn: the mod itself does it.
    write(app.dir.path(), "app/main.luau", ASKS);
    app.ws.reload();
    app.run("one", "one#g", 2);
    assert_eq!(app.ran("one"), Some(2));
    // Another plugin's is not told, whatever its mod is called.
    app.run("two", "one", 3);
    assert_eq!(app.ran("one"), Some(2));
    // Nor is one that may have no jobs now (the app loads again, so it forgot).
    app.allow("one", Grants::default());
    app.run("one", "one", 4);
    assert_eq!(app.ran("one"), None);
}

/// An agent may write the user's folder: a mod there gets no run of the plugin
/// it takes the place of, nor what the run carries.
#[test]
fn a_run_is_not_told_to_a_mod_in_the_plugin_s_place() {
    let mut app = Parts::open(JOBS, JOBS, &[("mods/two/main.luau", ASKS)]);
    app.run("two", "two", 1);
    assert_eq!(app.ran("two"), None);
    app.run("one", "one", 2);
    assert_eq!(app.ran("one"), Some(2));
}

/// Morning Brief (`examples/plugins/morning-brief`) in Simple: a run is told
/// to the user, then ended, once the chats are known.
#[test]
fn morning_brief_ends_each_run_it_is_told() {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plugin = root.join("examples/plugins/morning-brief");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = [root.join("examples/projects"), plugin.clone()];
    let mine = user.path().to_owned();
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, mine);
    let mut ws = Workspace::open(roots.granting(&plugin, JOBS), false);
    let package = std::path::absolute(&plugin).unwrap();
    let package = package.to_string_lossy().into_owned();
    let by = json!({ "plugin": package, "mod": "morning-brief" });
    let asked = |msg| data(json!({ "by": by, "msg": msg }));
    let at_nine = asked(json!({ "schedule": "brief", "daily": "09:00" }));
    // Who may comes first: asked for before that, a job would be refused.
    let first = sent(&mut ws, "jobs");
    assert_eq!(first[..2], [
        roster(std::slice::from_ref(&package)),
        at_nine
    ]);

    // At launch the run comes first: it waits for the chats.
    let run = json!({ "job": { "name": "brief", "run": "r1", "due": 1, "attempt": 1 } });
    ws.send("morning-brief", "morning-brief", data(run));
    assert_eq!(sent(&mut ws, "jobs"), []);
    let chats = json!([
        { "id": "a", "waiting": true }, { "id": "b", "unread": true }, { "id": "c" },
    ]);
    host(
        &mut ws,
        "chat",
        json!({ "available": true, "chats": chats }),
    );
    assert_eq!(sent(&mut ws, "jobs"), [asked(json!({ "done": "r1" }))]);
    let last = state(&ws, "morning-brief", "last");
    assert_eq!(
        last,
        Some("1 chat waits for your answer, 1 chat finished".into())
    );

    // Turned off by the user, the job goes.
    ws.send("morning-brief", "morning-brief", "switch".into());
    assert_eq!(sent(&mut ws, "jobs"), [asked(json!({ "cancel": "brief" }))]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}
