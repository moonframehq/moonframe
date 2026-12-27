//! `require`: what it finds, what it refuses, and whose rights it runs with.

use {
    super::*,
    crate::{
        AppLayer, Roots,
        entries::{Entries, RootPolicy},
    },
};

const SHOUT: &str = "return { say = function(text) return string.upper(text) end }";

/// What the mod `name` draws, a text.
fn drawn(ws: &Workspace, name: &str) -> String {
    match ws.slot(name).map(|slot| (slot.view(), slot.error())) {
        Some((Some(Node::Text(text)), None)) => text.text.clone(),
        other => panic!("no text for {name}: {other:?}"),
    }
}

/// Why the mod `name` did not load.
fn refused(ws: &Workspace, name: &str) -> String {
    ws.slot(name)
        .unwrap()
        .error()
        .expect("it loads")
        .to_string()
}

/// A mod that draws `value`, after `setup`.
fn draws(setup: &str, value: &str) -> String {
    format!("{setup}\nreturn mod {{ view = function() return ui.text({value}) end }}")
}

/// Opens an app with the mod `probe` and `files`.
fn open(probe: &str, files: &[(&str, &str)]) -> (tempfile::TempDir, Workspace) {
    let dir = app(&[("probe", probe)]);
    for (path, text) in files {
        write(dir.path(), path, text);
    }
    let ws = Workspace::open(dir.path(), false);
    (dir, ws)
}

#[test]
fn mods_components_and_modules_share_functions() {
    let probe = draws(
        r#"local shout = require("@lib/shout")
        local parts = require "./parts/words"
        local loud = use "loud""#,
        r#"shout.say(parts.word) .. loud {}"#,
    );
    let (_dir, ws) = open(&probe, &[
        ("lib/shout.luau", SHOUT),
        (
            "mods/probe/parts/words.luau",
            r#"return { word = require("./more/deep").word }"#,
        ),
        (
            "mods/probe/parts/more/deep.luau",
            r#"return { word = "hi" }"#,
        ),
        (
            "components/loud.luau",
            r#"local shout = require("@lib/shout")
            return component { build = function() return shout.say(" there") end }"#,
        ),
    ]);
    assert_eq!(drawn(&ws, "probe"), "HI THERE");
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(ws.module_names().collect::<Vec<_>>(), ["shout"]);
}

#[test]
fn a_module_runs_once_in_each_state_and_shares_nothing_between_them() {
    let counts = "local n = 0\nreturn { next = function() n += 1; return n end }";
    let probe = draws(
        r#"local a, b = require("@lib/count"), require("@lib/count")
        a.next()"#,
        "tostring(b.next()) .. tostring(rawequal(a, b))",
    );
    let (dir, _) = open(&probe, &[("lib/count.luau", counts)]);
    write(
        dir.path(),
        "mods/other/main.luau",
        &draws(r#"local a = require("@lib/count")"#, "tostring(a.next())"),
    );
    let ws = Workspace::open(dir.path(), false);
    assert_eq!(drawn(&ws, "probe"), "2true");
    assert_eq!(drawn(&ws, "other"), "1");
}

#[test]
fn what_a_module_returns_cannot_be_changed() {
    for change in [
        "shared.inner.list[1] = 2",
        "shared.new = 1",
        "table.insert(shared.inner.list, 2)",
    ] {
        let probe = draws(
            &format!("local shared = require(\"@lib/shared\")\n{change}"),
            "''",
        );
        let (_dir, ws) = open(&probe, &[(
            "lib/shared.luau",
            "return { inner = { list = { 1 } } }",
        )]);
        let error = refused(&ws, "probe");
        assert!(error.contains("readonly"), "{change}: {error}");
    }
    // One that holds itself is frozen too, not followed forever.
    let probe = draws(
        r#"local shared = require("@lib/loop")"#,
        "tostring(shared.me == shared)",
    );
    let (_dir, ws) = open(&probe, &[(
        "lib/loop.luau",
        "local t = {}\nt.me = t\nreturn t",
    )]);
    assert_eq!(drawn(&ws, "probe"), "true");
}

#[test]
fn what_it_cannot_give_says_why_and_where() {
    let files = [
        ("lib/a.luau", r#"return { b = require("@lib/b") }"#),
        ("lib/b.luau", r#"return { a = require("@lib/a") }"#),
        ("lib/fun.luau", "return function() end"),
        ("lib/spin.luau", "while true do end"),
        ("mods/secret.luau", "return {}"),
        ("mods/probe/components/card.luau", "return {}"),
    ];
    for (asked, expected) in [
        (
            "@lib/nope",
            "no module `@lib/nope`; there are: a, b, fun, spin",
        ),
        (
            "@lib/a",
            "modules that need each other: lib/a, which needs lib/b, which needs lib/a",
        ),
        (
            "@lib/fun",
            "lib/fun must return a table of what it shares, not a function",
        ),
        ("@lib/spin", "ran out of instructions"),
        ("@lib/../mods/secret", "no module"),
        (
            "./nope",
            "nope.luau (a copy of a mod needs the files beside its main.luau too)",
        ),
        ("./../secret", "without `..`"),
        ("./a//b", "without `..`"),
        ("../secret", "a module is \"@lib/<name>\""),
        ("/etc/passwd", "a module is \"@lib/<name>\""),
        ("secret", "a module is \"@lib/<name>\""),
        ("./components/card", "get it with `use`"),
    ] {
        let (_dir, ws) = open(&draws(&format!("\nrequire(\"{asked}\")"), "''"), &files);
        let error = refused(&ws, "probe");
        assert!(error.contains(expected), "{asked}: {error}");
        if !expected.contains("instructions") {
            assert!(error.contains("probe:2"), "{asked}: {error}");
        }
    }
}

#[cfg(unix)]
#[test]
fn a_link_leads_nowhere_outside_its_folder() {
    let probe = draws(r#"local far = require("./far")"#, "far.word");
    let (dir, _) = open(&probe, &[("outside.luau", r#"return { word = "out" }"#)]);
    let link = dir.path().join("mods/probe/far.luau");
    std::os::unix::fs::symlink(dir.path().join("outside.luau"), &link).unwrap();
    let ws = Workspace::open(dir.path(), false);
    assert!(refused(&ws, "probe").contains("a link out of the folder"));
    // Nor does a folder that is one.
    fs::remove_file(&link).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    write(elsewhere.path(), "far.luau", r#"return { word = "out" }"#);
    std::os::unix::fs::symlink(elsewhere.path(), dir.path().join("mods/probe/sub")).unwrap();
    write(
        dir.path(),
        "mods/probe/main.luau",
        &draws(r#"local far = require("./sub/far")"#, "far.word"),
    );
    let ws = Workspace::open(dir.path(), false);
    assert!(refused(&ws, "probe").contains("a link out of the folder"));
}

#[test]
fn a_reload_takes_the_new_text_and_a_missing_file_is_found_once_there() {
    let probe = draws(
        r#"local a, b = require("@lib/a"), require("./b")"#,
        "a.word .. b.word",
    );
    let (dir, mut ws) = open(&probe, &[("lib/a.luau", r#"return { word = "a" }"#)]);
    assert!(refused(&ws, "probe").contains("b.luau"));
    write(dir.path(), "mods/probe/b.luau", r#"return { word = "b" }"#);
    ws.reload();
    assert_eq!(drawn(&ws, "probe"), "ab");
    write(dir.path(), "lib/a.luau", r#"return { word = "A" }"#);
    write(dir.path(), "mods/probe/b.luau", r#"return { word = "B" }"#);
    ws.reload();
    assert_eq!(drawn(&ws, "probe"), "AB");
    // A broken edit keeps what ran.
    write(dir.path(), "mods/probe/b.luau", "return {");
    ws.reload();
    let slot = ws.slot("probe").unwrap();
    assert!(
        slot.error().unwrap().to_string().contains("./b:1"),
        "{:?}",
        slot.error()
    );
    assert!(matches!(slot.view(), Some(Node::Text(text)) if text.text == "AB"));
}

#[test]
fn a_higher_layer_replaces_a_module_but_a_package_only_has_its_own() {
    let word = |word: &str| format!("return {{ word = \"{word}\" }}");
    let says = |name: &str| draws(&format!("local it = require(\"@lib/{name}\")"), "it.word");
    let (toolbox, package, own, user) = (
        app(&[]),
        tempfile::tempdir().unwrap(),
        app(&[
            ("mine", &says("shared")),
            ("lone", &says("lone")),
            ("sneaky", &says("packaged")),
        ]),
        tempfile::tempdir().unwrap(),
    );
    write(toolbox.path(), "lib/shared.luau", &word("toolbox"));
    write(toolbox.path(), "lib/lone.luau", &word("lone"));
    write(own.path(), "lib/shared.luau", &word("app"));
    write(package.path(), "lib/shared.luau", &word("package"));
    write(package.path(), "lib/packaged.luau", &word("packaged"));
    write(package.path(), "mods/theirs/main.luau", &says("shared"));
    write(package.path(), "mods/borrows/main.luau", &says("lone"));
    let roots = Roots::profile(
        toolbox.path().to_owned(),
        [package.path().to_owned()],
        Some(AppLayer {
            path: own.path().to_owned(),
            keep: Vec::new(),
        }),
        None,
        user.path().to_owned(),
    );
    let ws = Workspace::open(roots, false);
    assert_eq!(drawn(&ws, "mine"), "app");
    assert_eq!(drawn(&ws, "lone"), "lone");
    // A package's files find its own first, then the app's.
    assert_eq!(drawn(&ws, "theirs"), "package");
    assert_eq!(drawn(&ws, "borrows"), "lone");
    // What only a package has is no one else's.
    assert!(refused(&ws, "sneaky").contains("no module `@lib/packaged`"));
}

#[test]
fn a_miniapps_modules_are_its_own() {
    let dir = app(&[(
        "plain",
        &draws(r#"local it = require("@lib/word")"#, "it.word"),
    )]);
    write(dir.path(), "lib/word.luau", r#"return { word = "app" }"#);
    let external = tempfile::tempdir().unwrap();
    write(
        external.path(),
        "mini/main.luau",
        &draws(r#"local it = require("@lib/word")"#, "it.word"),
    );
    write(
        external.path(),
        "mini/lib/word.luau",
        r#"return { word = "mini" }"#,
    );
    let entries = Entries::default();
    entries
        .add_root("user", external.path(), RootPolicy::default())
        .unwrap();
    entries
        .add_entry("user", "mini", external.path().join("mini"))
        .unwrap();
    let ws = Workspace::open(entries.apply(Roots::from(dir.path())), false);
    assert_eq!(drawn(&ws, "plain"), "app");
    assert_eq!(drawn(&ws, "user:mini"), "mini");
}

#[test]
fn a_check_loads_the_modules_nothing_uses() {
    let (_dir, ws) = open(&draws("", "'x'"), &[
        ("lib/broken.luau", "return {"),
        ("lib/fine.luau", "return {}"),
        ("lib/Bad Name.luau", "return {}"),
    ]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let problems = ws.module_problems();
    let names: Vec<&str> = problems.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["lib/Bad Name", "lib/broken"]);
    assert!(
        problems[0]
            .1
            .to_string()
            .contains("a module's file name is")
    );
}

#[test]
fn a_copy_of_a_mod_and_a_component_with_state_have_them_too() {
    let (dir, _) = open(&draws(r#"local it = require("./part")"#, "it.word"), &[
        ("mods/probe/part.luau", r#"return { word = "part" }"#),
        ("lib/word.luau", r#"return { word = "lib" }"#),
        (
            "components/keeps.luau",
            r#"local it = require("@lib/word")
            return component {
                init = function() return {} end,
                update = function() end,
                build = function() return ui.text(it.word) end,
            }"#,
        ),
        (
            "mods/both/main.luau",
            r#"local keeps = use "keeps"
            return mod { view = function()
                return ui.row { ui.mount { "probe", id = "copy" }, keeps { id = "one" } }
            end }"#,
        ),
    ]);
    let ws = Workspace::open(dir.path(), false);
    assert_eq!(drawn(&ws, "probe#copy"), "part");
    assert_eq!(drawn(&ws, "both/keeps#one"), "lib");
}

#[test]
fn a_received_window_has_its_own_files_and_the_readers_modules() {
    let dir = app(&[]);
    write(dir.path(), "lib/shared.luau", r#"return { word = "app" }"#);
    let sent = tempfile::tempdir().unwrap();
    let source = draws(
        r#"local mine, theirs = require("./part"), require("@lib/shared")"#,
        "mine.word .. theirs.word .. tostring(theirs.secret)",
    );
    write(sent.path(), "trip/main.luau", &source);
    write(
        sent.path(),
        "trip/part.luau",
        r#"return { word = "sent " }"#,
    );
    // Outside its folder, though beside it.
    write(sent.path(), "secret.luau", "return {}");
    let entries = Entries::default();
    entries
        .add_received("trip", sent.path().join("trip"))
        .unwrap();
    let ws = Workspace::open(entries.apply(Roots::from(dir.path())), false);
    assert_eq!(drawn(&ws, "received:trip"), "sent appnil");
}

#[test]
fn files_beside_a_mod_are_read_ahead_with_it() {
    let probe = draws(r#"local a = require("./a")"#, "a.word");
    let (dir, mut ws) = open(&probe, &[
        (
            "mods/probe/a.luau",
            r#"return { word = require "./more/b".word }"#,
        ),
        ("mods/probe/more/b.luau", r#"return { word = "ahead" }"#),
    ]);
    let ahead = ws.reader()(ws.roots().clone());
    // Changed since: what was read is what loads, as one moment's files.
    write(
        dir.path(),
        "mods/probe/a.luau",
        r#"return { word = "later" }"#,
    );
    write(
        dir.path(),
        "mods/probe/more/b.luau",
        r#"return { word = "later" }"#,
    );
    ws.set_roots_read(ahead);
    assert_eq!(drawn(&ws, "probe"), "ahead");
}

/// What a module adds to opening a state: a component as it is, and the same
/// one with its function in a module, rounds interleaved so a busy machine
/// weighs on both alike.
#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core opening_with_a_module -- --ignored --nocapture"]
fn opening_with_a_module() {
    let mounts = |name: &str| {
        format!(
            r#"local it = use "{name}"
            return mod {{ view = function()
                local all = {{}}
                for n = 1, 250 do all[n] = it {{ id = `i{{n}}` }} end
                return ui.column(all)
            end }}"#
        )
    };
    let body = "local function f(n) return if n < 2 then n else n * 2 end\nlocal T = { a = 1, b = { 2, 3 } }\n".repeat(12);
    let component = |head: &str| {
        format!(
            "{head}\nreturn component {{ init = function() return {{}} end, update = function() end, \
             build = function() return ui.text(tostring(f(2) + T.a)) end }}"
        )
    };
    let time = |name: &str| {
        let (dir, _) = open(&draws("", "''"), &[]);
        write(dir.path(), "components/plain.luau", &component(&body));
        write(
            dir.path(),
            "components/shared.luau",
            &component("local parts = require(\"@lib/parts\")\nlocal f, T = parts.f, parts.T"),
        );
        write(
            dir.path(),
            "lib/parts.luau",
            &format!("{body}return {{ f = f, T = T }}"),
        );
        write(dir.path(), "mods/probe/main.luau", &mounts(name));
        let start = std::time::Instant::now();
        let ws = Workspace::open(dir.path(), false);
        let took = start.elapsed().as_secs_f64() * 1e3;
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        took
    };
    let (mut plain, mut shared) = (Vec::new(), Vec::new());
    for _ in 0..25 {
        plain.push(time("plain"));
        shared.push(time("shared"));
    }
    for times in [&mut plain, &mut shared] {
        times.sort_by(f64::total_cmp);
    }
    eprintln!(
        "250 instances, ms: plain min {:.1} median {:.1}; with a module min {:.1} median {:.1}",
        plain[0], plain[12], shared[0], shared[12]
    );
}
