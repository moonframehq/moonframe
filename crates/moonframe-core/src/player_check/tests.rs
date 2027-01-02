mod examples;

use {
    super::*,
    crate::{AppLayer, entries::Entries},
    std::{cell::RefCell, fs, rc::Rc},
};

/// What one store file would hold, opened again for each launch.
#[derive(Clone, Default)]
struct Disk(Rc<RefCell<BTreeMap<String, Data>>>);

impl Persist for Disk {
    fn state(&self, key: &str) -> Option<Data> {
        self.0.borrow().get(key).cloned()
    }

    fn save_state(&self, key: &str, value: &Data) {
        self.0.borrow_mut().insert(key.to_owned(), value.clone());
    }

    fn topics(&self) -> BTreeMap<String, Data> {
        BTreeMap::new()
    }

    fn save_topic(&self, _: &str, _: &Data) {}
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The layers of a player, with the window in `folder` as its entry.
fn roots(folder: &Path) -> Roots {
    let root = repository();
    // The player's shell, with Simple's style and components.
    let app = folder.parent().unwrap().join("player");
    fs::create_dir_all(&app).unwrap();
    for (from, to) in [
        ("simple-player/main.luau", "main.luau"),
        ("simple/style.luau", "style.luau"),
    ] {
        fs::copy(root.join("apps").join(from), app.join(to)).unwrap();
    }
    fs::create_dir_all(app.join("components")).unwrap();
    for file in fs::read_dir(root.join("apps/simple/components")).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), app.join("components").join(file.file_name())).unwrap();
    }
    let entries = Entries::default();
    let name = entries.add_received("app", folder).unwrap();
    entries.set_on_mount([name]);
    entries.apply(Roots::bundled(root.join("app"), Vec::new(), AppLayer {
        path: app,
        keep: Vec::new(),
    }))
}

fn checked_over(files: &[(&str, &str)], disk: &Disk) -> Report {
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window");
    for (path, text) in files {
        let file = window.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    check(&roots(&window), &BTreeMap::new(), &mut || {
        Ok(Box::new(disk.clone()))
    })
}

fn checked(files: &[(&str, &str)]) -> Report {
    checked_over(files, &Disk::default())
}

/// A list of things to buy, which starts as `init` says and may add to
/// `state.items`.
fn list(fields: &str) -> String {
    format!(
        r#"return mod {{
            {fields},
            update = function(state, msg)
                if msg == "add" then table.insert(state.items, "milk") end
                if msg == "menu" then state.menu = not state.menu end
            end,
            view = function(state)
                return ui.column {{
                    ui.text(`{{#state.items}} things`),
                    ui.button {{ "Add", msg = "add" }},
                    ui.button {{ "Menu", msg = "menu" }},
                }}
            end,
        }}"#
    )
}

const KEEPS: &str = "init = function(previous) return previous or { items = {}, menu = false } end";

#[track_caller]
fn refused(report: &Report, location: &str, says: &str) {
    assert!(
        report.problems.iter().any(|problem| {
            problem.location.as_deref() == Some(location) && problem.message.contains(says)
        }),
        "{report:?}"
    );
}

#[test]
fn a_window_that_keeps_its_edits_passes() {
    let disk = Disk::default();
    let report = checked_over(&[("main.luau", &list(KEEPS))], &disk);
    assert_eq!(report.problems, []);
    assert_eq!(report.exercised, ["#shown"]);
    // The edit itself, in the store.
    let saved = disk.state("mod:received:app#shown").unwrap();
    assert!(matches!(saved.get("items"), Some(Data::List(items)) if !items.is_empty()));
}

#[test]
fn a_window_that_loses_its_edits_is_refused() {
    for (init, says) in [
        ("init = function() return { items = {} } end", "ignores"),
        (
            "saved = false, init = function(previous) return previous or { items = {} } end",
            "saved = false",
        ),
        // It reads `previous`, and drops what was added all the same.
        (
            "init = function(previous) local s = previous or {} s.items = {} return s end",
            "`items`",
        ),
    ] {
        refused(&checked(&[("main.luau", &list(init))]), "main.luau", says);
    }
}

#[test]
fn a_menu_may_start_closed() {
    let init = "init = function(previous) local s = previous or { items = {} } s.menu = false \
                return s end";
    assert_eq!(checked(&[("main.luau", &list(init))]).problems, []);
}

#[test]
fn records_lost_beside_a_kept_edit_are_told_by_their_place() {
    let data = |rows: Data, sort: &str| {
        Data::map([(
            "data",
            Data::map([("rows", rows), ("sort", Data::from(sort))]),
        )])
    };
    let rows = |rows: &[&str]| Data::List(rows.iter().map(|row| Data::from(*row)).collect());
    let first = data(rows(&["a"]), "name");
    let edited = data(rows(&["a", "b"]), "date");
    assert_eq!(lost(&first, &edited, &edited), None);
    let unsorted = data(rows(&["a", "b"]), "name");
    assert_eq!(lost(&first, &edited, &unsorted), None);
    let emptied = data(rows(&["a"]), "date");
    assert_eq!(
        lost(&first, &edited, &emptied).as_deref(),
        Some("data.rows")
    );
    // An empty table may come back as the other kind.
    let ticked = data(Data::map([("a", Data::Bool(true))]), "date");
    let none = data(rows(&[]), "date");
    assert_eq!(
        lost(&data(rows(&[]), "name"), &ticked, &none).as_deref(),
        Some("data.rows")
    );
}

const PARTS: &str = r#"
local counter = use "counter"
return mod {
    view = function()
        return ui.column { counter { id = "one" }, counter { id = "two" } }
    end,
}"#;

fn counter(init: &str) -> String {
    format!(
        r#"return component {{
            title = "Counter", category = "Data", description = "Counts.", example = {{ id = "x" }},
            init = {init},
            update = function(state) state.n += 1 end,
            build = function(_, state) return ui.button {{ `Count {{state.n}}`, msg = "more" }} end,
        }}"#
    )
}

#[test]
fn each_part_the_window_draws_is_checked_by_its_key() {
    let keeps = counter("function(previous) return previous or { n = 0 } end");
    let report = checked(&[("main.luau", PARTS), ("components/counter.luau", &keeps)]);
    assert_eq!(report.problems, []);
    assert_eq!(report.exercised, [
        "#shown/counter#one",
        "#shown/counter#two"
    ]);

    let forgets = counter("function() return { n = 0 } end");
    let report = checked(&[("main.luau", PARTS), ("components/counter.luau", &forgets)]);
    refused(&report, "components/counter.luau", "ignores");
}

#[test]
fn state_that_does_not_load_or_serialize_is_refused() {
    let says = r#"return mod {
        init = function(previous)
            if previous then error("cannot read it back") end
            return { n = 0 }
        end,
        update = function(state) state.n += 1 end,
        view = function(state) return ui.button { "Add", msg = "add" } end,
    }"#;
    refused(
        &checked(&[("main.luau", says)]),
        "main.luau",
        "cannot read it back",
    );

    let holds = r#"return mod {
        init = function(previous) return previous or { n = 0 } end,
        update = function(state) state.n += 1; state.made = function() end end,
        view = function(state) return ui.button { "Add", msg = "add" } end,
    }"#;
    refused(
        &checked(&[("main.luau", holds)]),
        "main.luau",
        "state is not kept",
    );
}

#[test]
fn a_store_that_loses_or_refuses_is_told() {
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window");
    fs::create_dir_all(&window).unwrap();
    fs::write(window.join("main.luau"), list(KEEPS)).unwrap();
    let roots = roots(&window);
    let report = check(&roots, &BTreeMap::new(), &mut || {
        Ok(Box::new(Disk::default()))
    });
    refused(&report, "received:app#shown", "was not saved");
    let report = check(&roots, &BTreeMap::new(), &mut || Err("disk full".into()));
    assert!(report.problems[0].message.contains("disk full"));
}

#[test]
fn a_window_that_does_not_load_or_asks_for_what_is_not_there_is_refused() {
    refused(
        &checked(&[("main.luau", "return mod {")]),
        "main.luau",
        "syntax error",
    );
    let missing =
        r#"local gone = use "no-such-part" return mod { view = function() return gone {} end }"#;
    refused(
        &checked(&[("main.luau", missing)]),
        "main.luau",
        "no-such-part",
    );
}

/// Both examples of the plan, as the exporter would check them.
#[test]
fn the_shipped_examples_keep_what_is_done_in_them() {
    for (example, part) in [("leads", "#shown/record-views#deals"), ("hours", "#shown")] {
        let main = repository().join(format!("apps/simple/examples/{example}/window/main.luau"));
        let main = fs::read_to_string(main).unwrap();
        let report = checked(&[("main.luau", &main)]);
        assert_eq!(report.problems, [], "{example}");
        assert!(
            report.exercised.iter().any(|edited| edited == part),
            "{example}: {report:?}"
        );
    }
}

#[test]
fn numbers_and_empty_tables_are_the_same_read_back() {
    let map = |entries: &[(&str, Data)]| {
        Data::map(entries.iter().map(|(key, value)| (*key, value.clone())))
    };
    assert!(same(
        &map(&[("n", Data::Integer(2)), ("rows", Data::List(Vec::new()))]),
        &map(&[
            ("n", Data::Number(2.0)),
            ("rows", Data::Map(BTreeMap::new()))
        ]),
    ));
    assert!(!same(&map(&[("n", Data::Integer(2))]), &map(&[])));
}
