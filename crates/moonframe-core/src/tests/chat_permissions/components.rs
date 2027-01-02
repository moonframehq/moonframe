//! Whose component runs in a plugin's mod where two plugins bring one name.
use {super::*, crate::Grants};

const READS: Grants = Grants {
    read_chats: true,
    suggest: false,
    tools: false,
    brief: false,
    start_chats: false,
    keep_chats: false,
    poke_chats: false,
    jobs: false,
    pages: false,
    trail: false,
    host: crate::Granted::NONE,
};

/// Draws `who`, in a component with state of its own when it is `kept`.
fn part(who: &str, kept: bool) -> String {
    let state = "init = function() return {} end, update = function(state) return state end,";
    format!(
        "return component {{ {} build = function() return ui.text '{who}' end }}",
        if kept {
            state
        } else {
            ""
        }
    )
}

/// A mod that uses both components, and mounts the mod `beside` when named.
fn user_of(beside: &str) -> String {
    let mount = if beside.is_empty() {
        String::new()
    } else {
        format!("ui.mount {{ '{beside}', id = 'in' }},")
    };
    format!(
        "local plain, kept = use 'plain-part', use 'kept-part'
        return mod {{ view = function()
            return ui.column {{ plain {{}}, kept {{ id = 'k' }}, {mount} }}
        end }}"
    )
}

/// The plugins `a` and `b`, each with its own parts and a mod of its name;
/// that of `a` shows the one of `b` too.
fn plugins(dir: &Path) -> [PathBuf; 2] {
    let folders = ["a", "b"].map(|name| dir.join(name));
    for (folder, name, beside) in [(&folders[0], "a", "mod-b"), (&folders[1], "b", "")] {
        write(
            folder,
            &format!("mods/mod-{name}/main.luau"),
            &user_of(beside),
        );
        write(folder, "components/plain-part.luau", &part(name, false));
        write(folder, "components/kept-part.luau", &part(name, true));
    }
    folders
}

/// Simple with these plugins, as the window has it.
fn simple(packages: &[PathBuf]) -> Roots {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let projects = root.join("examples/projects");
    let packages = std::iter::once(projects.clone()).chain(packages.iter().cloned());
    let user = root.join("target/no-such-user");
    Roots::profile(root.join("app"), packages, Some(app), None, user).trusting(&projects)
}

/// A small app with chats, where plugins may do only what the user allowed.
fn small(dir: &Path, packages: &[PathBuf]) -> Roots {
    let app = dir.join("app");
    write(&app, "main.luau", SHELL_SOURCE);
    write(&app, "providers/chat/provider.toml", "");
    write(&app, "components/empty-state.luau", &part("app", false));
    Roots::with_packages(app, packages.to_vec(), None)
}

fn lines(ws: &Workspace, name: &str) -> Vec<String> {
    drawn(ws, name).lines().map(str::to_owned).collect()
}

/// One it did not write could do in it all that the user lets that mod do.
#[test]
fn a_plugin_s_own_component_runs_in_its_mods() {
    let dir = tempfile::tempdir().unwrap();
    let folders = plugins(dir.path());
    let none = Grants::default();
    let suggests = Grants {
        suggest: true,
        ..none
    };
    for (a_may, b_may) in [
        (none, none),
        (none, READS),
        (READS, none),
        (READS, suggests),
    ] {
        let roots = small(dir.path(), &folders)
            .granting(&folders[0], a_may)
            .granting(&folders[1], b_may);
        let mut ws = Workspace::open(roots, false);
        for _ in 0..2 {
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
            // Its copy of the other's mod draws with the other's parts.
            assert_eq!(
                lines(&ws, "mod-a"),
                ["a", "a", "b", "b"],
                "{a_may:?} {b_may:?}"
            );
            assert_eq!(lines(&ws, "mod-b"), ["b", "b"], "{a_may:?} {b_may:?}");
            ws.reload();
        }
    }
}

/// Its styles come with it, and stay in its mods.
#[test]
fn a_plugin_s_own_component_keeps_its_styles() {
    let dir = tempfile::tempdir().unwrap();
    let folders = plugins(dir.path());
    for (folder, class) in folders.iter().zip([".of-a", ".of-b"]) {
        let styled = format!(
            "return component {{ styles = {{ ['{class}'] = {{ padding = 3 }} }},
                build = function() return ui.text 'x' end }}"
        );
        write(folder, "components/plain-part.luau", &styled);
    }
    let roots = small(dir.path(), &folders).granting(&folders[0], READS);
    let ws = Workspace::open(roots, false);
    let has = |name: &str, class: &str| {
        let selectors = ws.slot(name).unwrap().rules().selectors();
        selectors.contains(&class.to_owned())
    };
    assert!(has("mod-b", ".of-b"));
    assert!(!has("mod-a", ".of-b") && !has("mod-b", ".of-a"));
    // The one of `a` is used everywhere, as it is allowed more.
    let shared = ws.stylesheet().components.selectors();
    assert_eq!(shared, [".of-a"]);
}

/// Nor does what a mod mounts get the mounting plugin's parts, where the
/// mounted one asks for a name its own plugin does not have.
#[test]
fn a_mounted_mod_gets_no_component_of_the_plugin_around_it() {
    let dir = tempfile::tempdir().unwrap();
    let folders = plugins(dir.path());
    for name in ["plain-part", "kept-part"] {
        fs::remove_file(folders[1].join(format!("components/{name}.luau"))).unwrap();
    }
    let third = dir.path().join("c");
    write(&third, "components/plain-part.luau", &part("c", false));
    write(&third, "components/kept-part.luau", &part("c", true));
    let packages = [folders[0].clone(), folders[1].clone(), third.clone()];
    let roots = small(dir.path(), &packages).granting(&third, READS);
    let ws = Workspace::open(roots, false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert_eq!(lines(&ws, "mod-a"), ["a", "a", "c", "c"]);
}

/// The app's own is still the one used, whatever the plugin brings.
#[test]
fn a_name_the_app_has_stays_the_app_s_in_a_plugin() {
    let dir = tempfile::tempdir().unwrap();
    let folders = plugins(dir.path());
    let uses = "local empty = use 'empty-state'
        return mod { view = function() return empty { title = 'app' } end }";
    write(&folders[0], "mods/mod-c/main.luau", uses);
    write(
        &folders[0],
        "components/empty-state.luau",
        &part("taken", false),
    );
    let ws = Workspace::open(small(dir.path(), &folders), false);
    assert_eq!(lines(&ws, "mod-c"), ["app"]);
}

/// Linear changes issues on a click without asking, so what runs in it is
/// only what it came with and what the app has.
#[test]
fn nothing_of_another_plugin_runs_in_linear() {
    let dir = tempfile::tempdir().unwrap();
    let linear = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/linear");
    let names: Vec<String> = fs::read_dir(linear.join("components"))
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(!names.is_empty());
    for name in &names {
        write(dir.path(), &format!("components/{name}"), "error 'taken'");
    }
    let roots = simple(&[linear, dir.path().to_owned()]).granting(dir.path(), READS);
    let mut ws = Workspace::open(roots, false);
    ws.send(SHELL, SHELL, Data::map([("activity", "linear".into())]));
    for name in ["linear", "linear#shown", "linear#shown/linear-here#here"] {
        let slot = ws.slot(name).unwrap_or_else(|| panic!("no {name}"));
        assert!(slot.error().is_none(), "{name}: {:?}", slot.error());
    }
    assert!(!drawn(&ws, "linear#shown").is_empty());
}
