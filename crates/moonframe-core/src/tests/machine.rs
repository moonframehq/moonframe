use super::*;

#[test]
fn a_machine_reads_its_name_host_and_status() {
    use crate::MachineFit;
    let source = r#"return mod { view = function()
        return ui.machine {
            name = "default",
            host = "studio.local",
            control = true,
            fit = "cover",
            fps = 50,
            status = { stream = true },
            state = "open",
            grow = true,
        }
    end }"#;
    let dir = app(&[("vm", source)]);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("vm").unwrap();
    assert_eq!(slot.error().map(ToString::to_string), None);
    let Some(Node::Machine(machine)) = slot.view() else {
        panic!("expected a machine");
    };
    assert_eq!(machine.name, "default");
    assert_eq!(machine.host.as_deref(), Some("studio.local"));
    assert!(machine.control && machine.grow);
    assert_eq!(machine.fit, MachineFit::Cover);
    // Clamped to the most there are.
    assert_eq!(machine.fps, 10.);
    assert!(machine.status.is_some());
    // `state` stays the style state every element has.
    assert_eq!(machine.look.state.as_deref(), Some("open"));
}

#[test]
fn a_string_is_a_machines_name_and_never_an_option() {
    use crate::MachineFit;
    let source = r#"return mod { view = function() return ui.machine "dev" end }"#;
    let dir = app(&[("vm", source)]);
    let workspace = Workspace::open(dir.path(), false);
    let Some(Node::Machine(machine)) = workspace.slot("vm").unwrap().view() else {
        panic!("expected a machine");
    };
    assert_eq!(
        (machine.name.as_str(), machine.fit),
        ("dev", MachineFit::Contain)
    );
    assert!(!machine.control);
    assert_eq!(machine.fps, 10.);

    let source =
        r#"return mod { view = function() return ui.machine { name = "--help", fps = 0 } end }"#;
    let dir = app(&[("vm", source)]);
    let workspace = Workspace::open(dir.path(), false);
    let error = workspace
        .slot("vm")
        .unwrap()
        .error()
        .map(ToString::to_string);
    assert!(error.is_some_and(|error| error.contains("not starting with -")));
}

#[test]
fn control_of_a_machine_outlives_a_live_edit_but_not_the_app() {
    let component = "components/machine-screen.luau";
    let bundled = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        component,
        &fs::read_to_string(bundled.join(component)).unwrap(),
    );
    let source = r#"local screen = use "machine-screen"
        return mod { view = function() return screen { id = "main" } end }"#;
    write(dir.path(), "main.luau", source);
    let memory = Memory::default();
    let launch = || Workspace::open_with(dir.path(), false, Some(Box::new(memory.clone())));
    let key = "shell/machine-screen#main";
    let assert_control = |workspace: &Workspace, expected| {
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        let state = workspace.slot(key).unwrap().state().unwrap().unwrap();
        assert_eq!(state.get("control"), Some(&Data::Bool(expected)));
    };
    let mut workspace = launch();
    assert_control(&workspace, false);
    let take = Data::Map([("control".to_owned(), Data::Bool(true))].into());
    workspace.send(key, key, take);
    assert_control(&workspace, true);
    workspace.reload();
    assert_control(&workspace, true);
    workspace.flush();
    drop(workspace);
    assert_control(&launch(), false);
}
