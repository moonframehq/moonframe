use {
    crate::{
        Data, ReadAhead, Roots, SHELL, Workspace,
        component::{Library, later},
    },
    std::{
        collections::BTreeMap,
        fs,
        path::{Path, PathBuf},
        time::Duration,
    },
};

fn write(root: &Path, file: &str, text: &str) {
    let path = root.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A shell drawing `card`, and the class of `badge` once told to, with
/// `loud` styled by two components that nothing uses.
fn app() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"
local card = use "card"
return mod {
	init = function() return { loud = false } end,
	update = function(state, msg) state.loud = msg.loud end,
	view = function(state)
		return ui.column { card {}, ui.text { "hi", class = if state.loud then "loud" else nil } }
	end,
}"#,
    );
    let component = |styles: &str| {
        format!(
            "return component {{ title = 'Named', styles = {styles}, \
             build = function() return ui.text {{ 'part', class = 'card' }} end, example = {{}} }}"
        )
    };
    for (name, styles) in [
        ("a-late", "{ ['.loud'] = { radius = 1, gap = 1 } }"),
        ("card", "{ ['.card'] = { radius = 8 } }"),
        ("row-kit", "{ row = { gap = 3 } }"),
        ("unused", "{ ['.never'] = { radius = 2 } }"),
        ("z-late", "{ ['.loud'] = { radius = 9 } }"),
    ] {
        write(
            dir.path(),
            &format!("components/{name}.luau"),
            &component(styles),
        );
    }
    write(
        dir.path(),
        "components/demos/card.luau",
        "local card = use 'card' return mod { view = function() return card {} end }",
    );
    dir
}

fn lazily(root: &Path) -> Workspace {
    let ahead = ReadAhead::for_window(Roots::from(root), BTreeMap::new());
    Workspace::open_for_window_read(ahead, false, None, BTreeMap::new())
}

/// How an element of `class` looks, at rest and in every state.
fn looks(workspace: &Workspace, class: &str) -> Vec<crate::Resolved> {
    let look = crate::Look {
        class: vec![class.to_owned()],
        ..crate::Look::default()
    };
    let states = [
        (false, false, false),
        (true, true, false),
        (false, false, true),
    ];
    let resolve = |(selected, focus, disabled)| {
        let states = crate::States {
            selected,
            focus,
            disabled,
        };
        let local = crate::Rules::default();
        workspace
            .stylesheet()
            .resolve_in(crate::Part::Text, &look, states, &local)
    };
    states.into_iter().map(resolve).collect()
}

fn names(workspace: &Workspace) -> Vec<&str> {
    let components = workspace.components().iter();
    components
        .map(|component| component.name.as_str())
        .collect()
}

#[test]
fn a_component_loads_as_a_view_first_draws_what_it_styles() {
    let app = app();
    let mut window = lazily(app.path());
    assert!(window.problems().is_empty(), "{:?}", window.problems());
    assert_eq!(names(&window), ["card", "row-kit"]);
    window.send("", SHELL, Data::map([("loud", Data::Bool(true))]));
    assert_eq!(names(&window), ["a-late", "card", "row-kit", "z-late"]);
    // Laid in the same order as if all had loaded at once.
    let all = Workspace::open_for_window(app.path(), false, None, BTreeMap::new());
    for class in ["card", "loud"] {
        assert_eq!(looks(&window, class), looks(&all, class), "{class}");
    }
    // An edit reads them all again, as it always has.
    window.reload();
    assert_eq!(window.components(), all.components());
    assert_eq!(window.stylesheet(), all.stylesheet());
}

#[test]
fn the_components_window_gets_everything_from_another_thread() {
    let app = app();
    let mut window = lazily(app.path());
    assert_eq!(window.catalogue_progress(), None);
    let job = window.catalogue_job().unwrap();
    assert_eq!(window.catalogue_progress(), Some((0, 5)));
    // What a view needs meanwhile does not make the job stale.
    window.send("", SHELL, Data::map([("loud", Data::Bool(true))]));
    let prepared = std::thread::spawn(|| job.run().unwrap()).join().unwrap();
    assert_eq!(window.catalogue_progress(), Some((5, 5)));
    assert!(window.show_catalogue(prepared, "card"));
    assert_eq!(window.catalogue_progress(), None);
    assert!(window.demo("card").is_none());
    assert!(window.load_more_demos(Duration::ZERO));
    // The chosen one's demo comes first.
    assert!(
        window
            .demo("card")
            .is_some_and(|(_, slot)| slot.view().is_some())
    );
    assert!(window.demo("a-late").is_none());
    while window.load_more_demos(Duration::ZERO) {}
    assert!(window.catalogue_job().is_none());

    let mut all = Workspace::open_for_window(app.path(), false, None, BTreeMap::new());
    all.show_demos(true);
    assert_eq!(window.components(), all.components());
    assert_eq!(window.stylesheet(), all.stylesheet());
    for name in names(&all) {
        assert_eq!(window.demo(name).is_some(), all.demo(name).is_some());
    }
}

#[test]
fn a_catalogue_from_before_an_edit_is_not_shown() {
    let app = app();
    let mut window = lazily(app.path());
    let job = window.catalogue_job().unwrap();
    write(
        app.path(),
        "components/card.luau",
        "return component { build = function() end }",
    );
    window.reload();
    let rules = window.stylesheet().clone();
    assert!(!window.show_catalogue(job.run().unwrap(), ""));
    assert_eq!(window.stylesheet(), &rules);
    assert!(window.catalogue_job().is_some());
}

/// The components are the same then, so only the load tells.
#[test]
fn a_demo_edited_while_the_catalogue_is_made_is_not_shown_as_it_was() {
    let app = app();
    let mut window = lazily(app.path());
    let prepared = window.catalogue_job().unwrap().run().unwrap();
    let edited = "return mod { view = function() return ui.text { 'edited' } end }";
    write(app.path(), "components/demos/card.luau", edited);
    window.reload();
    assert!(!window.show_catalogue(prepared, "card"));
    let again = window.catalogue_job().unwrap().run().unwrap();
    assert!(window.show_catalogue(again, "card"));
    let card = window.components().iter().find(|c| c.name == "card");
    assert_eq!(card.unwrap().demo.as_ref().unwrap().source, edited);
}

/// Nothing made on another thread fits a stylesheet that cannot be read:
/// asked for again and again, the window would never leave its progress bar.
#[test]
fn the_components_window_opens_while_the_stylesheet_is_broken() {
    let app = app();
    let mut window = lazily(app.path());
    let job = window.catalogue_job().unwrap();
    write(app.path(), "style.luau", "return {");
    window.reload();
    assert!(!window.show_catalogue(job.run().unwrap(), ""));
    assert!(window.catalogue_job().is_none());
    window.show_demos(true);
    assert!(window.demo("card").is_some());
}

/// Every class a shipped component styles is one its text was read to
/// style: missing one, a window would draw it bare.
#[test]
fn shipped_components_wait_for_every_class_they_style() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let apps = [root.join("app"), root.join("apps/simple")];
    let files: BTreeMap<String, PathBuf> = Roots::new(apps).entries("components", "luau");
    let library = Library::read(files);
    let (now, waiting) = later::split(&library, std::iter::empty());
    let classes = waiting.classes();
    let sheet = crate::Stylesheet::default();
    let mut waits = 0;
    for component in library.catalogue_without_previews(&sheet) {
        if now.contains(&component.name) {
            continue;
        }
        waits += 1;
        assert!(component.tab.is_none(), "{} is a tab", component.name);
        for selector in component.rules.selectors() {
            let changed = selector.split_whitespace().next_back().unwrap();
            let class = changed.split(':').next().unwrap().strip_prefix('.');
            let class = class.unwrap_or_else(|| panic!("{}: {selector}", component.name));
            assert!(
                classes
                    .get(class)
                    .is_some_and(|names| names.contains(&component.name)),
                "{}: {selector}",
                component.name
            );
        }
    }
    // Most can: else a launch loads what it need not.
    assert!(
        waits > now.len() * 3,
        "{waits} wait, {} do not: {now:?}",
        now.len()
    );
}

/// The real app: each class it draws looks as it does with all loaded.
#[test]
fn simple_opens_with_a_part_of_its_components_and_the_same_look() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::new([root.join("app"), root.join("apps/simple")]);
    let all = Workspace::open_for_window(roots.clone(), false, None, BTreeMap::new());
    let ahead = ReadAhead::for_window(roots, BTreeMap::new());
    let window = Workspace::open_for_window_read(ahead, false, None, BTreeMap::new());
    assert!(
        window.components().len() * 4 < all.components().len() * 3,
        "{} of {}",
        window.components().len(),
        all.components().len()
    );
    let mut drawn = std::collections::BTreeSet::new();
    for owner in std::iter::once(SHELL).chain(window.mods.keys().map(String::as_str)) {
        let view = window.slot(owner).and_then(|slot| slot.view());
        let view = format!("{view:?}");
        for (at, start) in view.match_indices("class: [") {
            let classes = view[at + start.len()..].split(']').next().unwrap();
            drawn.extend(classes.split('"').skip(1).step_by(2).map(str::to_owned));
        }
    }
    assert!(drawn.len() > 10, "{drawn:?}");
    for class in drawn {
        assert_eq!(looks(&window, &class), looks(&all, &class), "{class}");
    }
}
