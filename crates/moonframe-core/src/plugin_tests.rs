//! A plugin's own tests: the Luau files in its `tests/`, each a table of
//! functions by what they check, run on a headless [`Workspace`] with the
//! plugin in it. No provider runs: a test says what they answered, and reads
//! what the plugin sent them (`moonframe mod test`, docs/plugins.md).

use {
    crate::{
        Action, Awake, Data, Error, Node, PROVIDER, Request, SHELL, TOPIC, Workspace,
        component::Library,
        vm::{self, Meter},
    },
    mlua::{Function, IntoLuaMulti, Lua, Table, Value},
    std::{cell::RefCell, collections::BTreeMap, rc::Rc},
};

const HELPERS: &str = include_str!("plugin_tests/helpers.luau");
/// How much of a value a failed comparison shows.
const SHOWN: usize = 2048;

/// What a test asks of whoever runs it.
pub trait Bench {
    /// The app `name` as it first opens, with the plugin in it.
    fn open(&self, name: &str) -> Result<Workspace, String>;
    /// The JSON file at `path` in the plugin's folder.
    fn json(&self, path: &str) -> Result<Data, String>;
}

/// One test, by name, and why it failed if it did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub test: String,
    pub problem: Option<String>,
}

/// Runs the tests `source` holds, in the order of their names. `name` is what
/// errors call the file.
pub fn run(name: &str, source: &str, bench: Rc<dyn Bench>) -> Result<Vec<Outcome>, Error> {
    let meter = Meter::default();
    let lua = vm::open(name, &meter, &Library::default(), vm::MEMORY)?;
    let helpers: Table = vm::text(&lua, HELPERS, "helpers").call(host(&lua, bench)?)?;
    let tests: BTreeMap<String, Function> = vm::text(&lua, source, name).call(())?;
    if tests.is_empty() {
        return Err(Error::new("holds no tests; it returns a table of them"));
    }
    let outcomes = tests.into_iter().map(|(test, check)| {
        meter.reset();
        let problem = check.call::<()>(helpers.clone()).err();
        // The message names the test's line; the stack under it is the runner's.
        let problem = problem.map(|error| {
            let text = Error::from(error).to_string();
            let message = text.split("\nstack traceback:").next();
            message.unwrap_or_default().to_owned()
        });
        // Luau sees only the small table around an opened app, not the
        // hundreds of MB behind it, so it would keep those of every test.
        lua.gc_collect()?;
        Ok(Outcome { test, problem })
    });
    Ok(outcomes.collect::<mlua::Result<_>>()?)
}

/// What the helpers raise at the test's own line, then the value.
fn answer(lua: &Lua, result: Result<Data, String>) -> mlua::Result<(Option<String>, Value)> {
    Ok(match result {
        Ok(value) => (None, value.to_lua(lua)?),
        Err(problem) => (Some(problem), Value::Nil),
    })
}

fn host(lua: &Lua, bench: Rc<dyn Bench>) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    let files = bench.clone();
    table.raw_set(
        "json",
        lua.create_function(move |lua, path: String| answer(lua, files.json(&path)))?,
    )?;
    table.raw_set(
        "open",
        lua.create_function(move |lua, name: String| {
            let opened = (bench.open(&name)).and_then(|ws| fine(&ws).map(|()| ws));
            match opened {
                Ok(ws) => (None::<String>, app(lua, ws)?).into_lua_multi(lua),
                Err(problem) => problem.into_lua_multi(lua),
            }
        })?,
    )?;
    table.raw_set(
        "show",
        lua.create_function(|_, value: Value| {
            Ok(match Data::read(&value) {
                Ok(data) => data.to_luau_line(SHOWN),
                Err(_) => format!("a {}", value.type_name()),
            })
        })?,
    )?;
    Ok(table)
}

/// An app a test opened.
struct App {
    ws: Workspace,
    /// What mods sent providers that the test has not read yet, by provider.
    unread: Vec<(String, Data)>,
}

/// The functions a test drives an open app with, over `ws`.
fn app(lua: &Lua, ws: Workspace) -> mlua::Result<Table> {
    let app = Rc::new(RefCell::new(App {
        ws,
        unread: Vec::new(),
    }));
    let table = lua.create_table()?;
    let method = |name: &str, call: fn(&mut App, Args) -> Result<Data, String>| {
        let app = app.clone();
        let call = lua.create_function(move |lua, args: (Value, Value, Value)| {
            answer(lua, call(&mut app.borrow_mut(), Args(args)))
        })?;
        table.raw_set(name, call)
    };
    method("host", |App { ws, .. }, args| {
        ws.set_host(&args.name()?, args.second()?);
        fine(ws).map(|()| Data::Nil)
    })?;
    method("send", |App { ws, .. }, args| {
        let to = args.name()?;
        let msg = args.second()?;
        match args.third()?.as_str().filter(|from| *from != to) {
            Some(from) => ws.send(from, &to, msg),
            // Pressed, as some requests are only the user's to make. Only a
            // command of the app comes back, and this sends none.
            None => {
                ws.dispatch_press(&to, &Action::Send { to: None, msg });
            },
        }
        fine(ws).map(|()| Data::Nil)
    })?;
    method("topic", |App { ws, .. }, args| {
        let topic = format!("{TOPIC}{}", args.name()?);
        ws.send(SHELL, &topic, args.second()?);
        fine(ws).map(|()| Data::Nil)
    })?;
    method("answer", |App { ws, .. }, args| {
        let from = format!("{PROVIDER}{}", args.name()?);
        let to = args.third()?;
        let to = to.as_str().ok_or("the third argument is the mod told")?;
        ws.send(&from, to, args.second()?);
        fine(ws).map(|()| Data::Nil)
    })?;
    method("text", |App { ws, .. }, args| {
        text(ws, &args.name()?).map(Data::from)
    })?;
    method("state", |App { ws, .. }, args| {
        let name = args.name()?;
        let slot = ws.slot(&name).ok_or_else(|| missing(&name))?;
        match slot.state() {
            Some(state) => state.map_err(|error| error.to_string()),
            None => Ok(Data::Nil),
        }
    })?;
    method("sent", |App { ws, unread }, args| {
        let to = args.name()?;
        let sent = ws.take_outbox().into_iter();
        unread.extend(sent.map(|(provider, _, msg)| (provider, msg)));
        let (sent, rest) = (std::mem::take(unread).into_iter())
            .partition::<Vec<_>, _>(|(provider, _)| *provider == to);
        *unread = rest;
        Ok(Data::List(sent.into_iter().map(|(_, msg)| msg).collect()))
    })?;
    method("asked", |App { ws, .. }, _| {
        let asked = ws.take_requests().into_iter();
        Ok(Data::List(asked.map(|(_, asked)| request(asked)).collect()))
    })?;
    Ok(table)
}

struct Args((Value, Value, Value));

impl Args {
    fn name(&self) -> Result<String, String> {
        match &self.0.0 {
            Value::String(name) => Ok(name.to_string_lossy()),
            other => Err(format!(
                "the first argument is a name, not a {}",
                other.type_name()
            )),
        }
    }

    fn second(&self) -> Result<Data, String> {
        Data::read(&self.0.1).map_err(|error| error.to_string())
    }

    fn third(&self) -> Result<Data, String> {
        Data::read(&self.0.2).map_err(|error| error.to_string())
    }
}

fn missing(name: &str) -> String {
    format!("no mod `{name}` is open")
}

/// Whether every mod still draws and updates.
fn fine(ws: &Workspace) -> Result<(), String> {
    let problems = ws.problems();
    if problems.is_empty() {
        return Ok(());
    }
    let problems = problems
        .iter()
        .map(|(name, error)| format!("{name}: {error}"));
    Err(problems.collect::<Vec<_>>().join("\n"))
}

/// The texts and button labels `name` draws, in order, parted by ` | `; those
/// of a popover only while it is open.
fn text(ws: &Workspace, name: &str) -> Result<String, String> {
    fn walk(node: &Node, out: &mut Vec<String>) {
        match node {
            Node::Text(text) => out.push(text.text.to_string()),
            Node::Button(button) => out.push(button.label.clone()),
            Node::Stack(stack) => stack.children.iter().for_each(|child| walk(child, out)),
            Node::Panel(panel) => panel.children.iter().for_each(|child| walk(child, out)),
            Node::Popover(popover) => {
                popover.anchor.iter().for_each(|child| walk(child, out));
                if popover.open {
                    walk(&popover.content, out);
                }
            },
            _ => {},
        }
    }
    let slot = ws.slot(name).ok_or_else(|| missing(name))?;
    let mut out = Vec::new();
    if let Some(view) = slot.view() {
        walk(view, &mut out);
    }
    Ok(out.join(" | "))
}

/// What a mod asked of the app, as a test reads it.
fn request(request: Request) -> Data {
    match request {
        Request::Notify(told) => Data::map([
            ("to", "app:notify".into()),
            ("title", told.title.into()),
            ("body", told.body.into()),
        ]),
        Request::Awake(Awake::Hold { display, .. }) => Data::map([
            ("to", "app:awake".into()),
            ("hold", true.into()),
            ("display", display.into()),
        ]),
        Request::Awake(Awake::Release) => {
            Data::map([("to", "app:awake".into()), ("hold", false.into())])
        },
        other => Data::map([("shown", format!("{other:?}").into())]),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use {super::*, std::fs};

    /// An app of one mod, `count`, in a folder of its own.
    struct One(tempfile::TempDir);

    impl Bench for One {
        fn open(&self, name: &str) -> Result<Workspace, String> {
            if name != "one" {
                return Err(format!("no app `{name}`"));
            }
            Ok(Workspace::open(self.0.path().to_owned(), false))
        }

        fn json(&self, path: &str) -> Result<Data, String> {
            Err(format!("no {path}"))
        }
    }

    fn ran(source: &str) -> Result<Vec<Outcome>, Error> {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("mods/count")).unwrap();
        fs::write(
            dir.path().join("main.luau"),
            r#"return mod { view = function() return ui.region "right" end }"#,
        )
        .unwrap();
        fs::write(
            dir.path().join("mods/count/main.luau"),
            r#"return mod {
                region = "right",
                init = function() return { n = 0 } end,
                update = function(state, msg)
                    if msg == "break" then error "broken" end
                    state.n += 1
                    return state, { send "provider:clock" { start = state.n } }
                end,
                view = function(state) return ui.text(`{state.n} times`) end,
            }"#,
        )
        .unwrap();
        run("tests/count.luau", source, Rc::new(One(dir)))
    }

    #[test]
    fn an_app_goes_with_the_test_that_opened_it() {
        let outcomes = ran(r#"
            local opened = setmetatable({}, { __mode = "k" })
            return {
                ["a opens"] = function(test)
                    opened[test.open "one"] = true
                    assert(next(opened) ~= nil)
                end,
                ["b finds none"] = function() assert(next(opened) == nil) end,
            }"#)
        .unwrap();
        assert!(
            outcomes.iter().all(|one| one.problem.is_none()),
            "{outcomes:?}"
        );
    }

    #[test]
    fn a_test_drives_the_plugin_and_a_failure_names_its_line() {
        let outcomes = ran(r#"return {
            ["a counts"] = function(test)
                local app = test.open "one"
                app.send("count", "add")
                test.has(app.text "count", "1 times")
                test.equal(app.state "count", { n = 1 })
                test.equal(app.sent "clock", { { start = 1 } })
                test.equal(app.sent "clock", {})
            end,
            ["b differs"] = function(test)
                test.equal({ n = 1 }, { n = 1, m = 2 })
            end,
            ["c breaks"] = function(test)
                test.open("one").send("count", "break")
            end,
            ["d is elsewhere"] = function(test) test.open "two" end,
            ["e never ends"] = function() while true do end end,
        }"#)
        .unwrap();
        let problems: Vec<Option<&str>> =
            outcomes.iter().map(|one| one.problem.as_deref()).collect();
        assert_eq!(problems[0], None);
        for (at, parts) in [
            (1, &["tests/count.luau:11", "m = 2"][..]),
            (2, &["tests/count.luau:14", "broken"]),
            (3, &["tests/count.luau:16", "no app `two`"]),
            (4, &["endless loop"]),
        ] {
            let problem = problems[at].unwrap();
            assert!(parts.iter().all(|part| problem.contains(part)), "{problem}");
        }
    }

    #[test]
    fn a_file_without_tests_is_a_problem() {
        for source in ["return {}", "return 1", "return { one = 1 }", "nonsense"] {
            assert!(ran(source).is_err(), "{source}");
        }
    }
}
