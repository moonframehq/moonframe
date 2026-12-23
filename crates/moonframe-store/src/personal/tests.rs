use {
    super::*,
    moonframe_core::{
        Acting, Node, SemanticAction, Space, Stack, ViewAct, Weight,
        personal::{Property, Value},
    },
    std::{fs, path::Path, sync::mpsc, time::Duration},
    tempfile::TempDir,
};

const LOOKS: &str = include_str!("../../../../app/mods/looks/main.luau");
const TABS: &str = include_str!("../../../../app/components/tabs.luau");
const FILE: &str = "mods/looks/main.luau";

fn project() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("mods/looks")).unwrap();
    fs::create_dir(root.join("components")).unwrap();
    fs::write(
        root.join("main.luau"),
        r#"return mod { view = function() return ui.mount "looks" end }"#,
    )
    .unwrap();
    fs::write(
        root.join("style.luau"),
        include_str!("../../../../app/style.luau"),
    )
    .unwrap();
    fs::write(root.join(FILE), LOOKS).unwrap();
    fs::write(root.join("components/tabs.luau"), TABS).unwrap();
    dir
}

fn profile(dir: &Path) -> Profile {
    Profile::new(dir.to_owned(), "org.example.Layout.work".into()).unwrap()
}

fn gap(id: &str, space: Space) -> Change {
    Change {
        key: Key {
            owner: "looks".into(),
            target: SemanticAction {
                action: "looks.layout".into(),
                id: id.into(),
            },
            property: Property::Gap,
        },
        expected: Value::StyleGap(10),
        desired: Value::Gap(space),
    }
}

fn row<'a>(ws: &'a Workspace, change: &Change) -> &'a Stack {
    fn find<'a>(node: &'a Node, target: &SemanticAction) -> Option<&'a Stack> {
        let Node::Stack(stack) = node else {
            return None;
        };
        if node.semantic_action() == Some(target) {
            return Some(stack);
        }
        stack.children.iter().find_map(|child| find(child, target))
    }
    find(
        ws.slot("looks").unwrap().view().unwrap(),
        &change.key.target,
    )
    .unwrap()
}

// Only the headless harness blocks. Also verify callback thread affinity.
type Done = Box<dyn FnOnce(Result<Snapshot>) + Send>;

fn wait(start: impl FnOnce(Done) -> Result<()>) -> Result<Snapshot> {
    let (tx, rx) = mpsc::channel();
    start(Box::new(move |result| {
        tx.send((thread::current().id(), result)).unwrap();
    }))?;
    let (worker, result) = rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_ne!(worker, thread::current().id());
    result
}

fn open(root: &Path, profile: &Profile) -> (Workspace, Snapshot) {
    let mut ws = Workspace::open(root, false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let snapshot = wait(|done| profile.load(done)).unwrap();
    snapshot.install(&mut ws).unwrap();
    (ws, snapshot)
}

fn save(ws: &mut Workspace, old: &Snapshot, change: &Change) -> Snapshot {
    let new = wait(|done| old.set(ws, change.clone(), done)).unwrap();
    new.install(ws).unwrap();
    new
}

#[test]
fn shipped_layout_picker_restart_click_rebase_resolve_and_selective_reset() {
    let project = project();
    let state = tempfile::tempdir().unwrap();
    let root = project.path();
    let file = root.join(FILE);
    let joined = gap("joined", Space::Large);
    let across = gap("across", Space::Small);
    {
        let (mut ws, empty) = open(root, &profile(state.path()));
        assert_eq!(ws.personal_baseline(&joined.key), Ok(joined.expected));
        let first = save(&mut ws, &empty, &joined);
        save(&mut ws, &first, &across);
        assert_eq!(fs::read_to_string(&file).unwrap(), LOOKS);
    }

    let (mut ws, both) = open(root, &profile(state.path()));
    assert_eq!(row(&ws, &joined).frame.gap, Some(Space::Large));
    assert_eq!(row(&ws, &across).frame.gap, Some(Space::Small));
    let hit = ws
        .view_tree("looks", &|_| true, &|_, _| None)
        .unwrap()
        .nodes
        .into_iter()
        .find(|n| n.semantic.as_ref() == Some(&joined.key.target))
        .unwrap();
    assert!(
        ws.view_act("looks", &|_| false, &hit.reference, &ViewAct::Click)
            .is_err()
    );
    let Acting::Send { owner, action } = ws
        .view_act("looks", &|_| true, &hit.reference, &ViewAct::Click)
        .unwrap()
    else {
        panic!()
    };
    ws.dispatch(&owner, &action);
    assert!(row(&ws, &joined).selected);
    let work = ws.slot("looks").unwrap().state().unwrap().unwrap();
    let unrelated = LOOKS.replace("Across the window", "Across this window");
    fs::write(&file, &unrelated).unwrap();
    ws.reload();
    assert!(row(&ws, &joined).selected);
    assert_eq!(row(&ws, &joined).frame.gap, Some(Space::Large));
    let one = wait(|done| both.reset(&across.key, done)).unwrap();
    one.install(&mut ws).unwrap();
    assert_eq!(row(&ws, &across).frame.gap, None);
    assert_eq!(row(&ws, &joined).frame.gap, Some(Space::Large));

    let upstream = unrelated.replace("gap = 10, radius = 8", "gap = 12, radius = 8");
    assert_ne!(unrelated, upstream);
    fs::write(&file, &upstream).unwrap();
    ws.reload();
    assert_eq!(row(&ws, &joined).frame.gap, None);
    assert_eq!(
        ws.personal_status(&joined.key),
        Some(Err(Conflict::Changed(Value::StyleGap(12))))
    );
    let reviewed = Change {
        expected: ws.personal_baseline(&joined.key).unwrap(),
        ..joined.clone()
    };
    let resolved = save(&mut ws, &one, &reviewed);
    assert_eq!(row(&ws, &joined).frame.gap, Some(Space::Large));
    let cleared = wait(|done| resolved.reset(&joined.key, done)).unwrap();
    cleared.install(&mut ws).unwrap();
    assert_eq!(row(&ws, &joined).frame.gap, None);
    assert_eq!(ws.slot("looks").unwrap().state().unwrap().unwrap(), work);
    assert_eq!(fs::read_to_string(file).unwrap(), upstream);
    assert!(open(root, &profile(state.path())).1.changes().is_empty());
}

#[test]
fn profile_app_and_out_of_order_completion_are_isolated() {
    let project = project();
    let first = tempfile::tempdir().unwrap();
    let second = tempfile::tempdir().unwrap();
    let root = project.path();
    let p = profile(first.path());
    let (mut ws, initial) = open(root, &p);
    let (other_window, stale) = open(root, &p);
    let joined = gap("joined", Space::Normal);
    let saved = save(&mut ws, &initial, &joined);
    let late = wait(|done| stale.set(&other_window, gap("auto", Space::None), done));
    assert!(matches!(late, Err(Error::Conflict(Conflict::Stale))));
    assert!(initial.install(&mut ws).is_err());
    for foreign in [
        profile(second.path()),
        Profile::new(first.path().into(), "org.example.layout.work".into()).unwrap(),
    ] {
        let (mut other, empty) = open(root, &foreign);
        assert!(empty.changes().is_empty());
        assert!(saved.install(&mut other).is_err());
        assert_eq!(row(&other, &joined).frame.gap, None);
    }
    let (_, loaded) = open(root, &p);
    assert_eq!(loaded.changes(), &[joined]);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [p.path(), p.path().parent().unwrap().to_owned()] {
            assert_eq!(fs::metadata(path).unwrap().permissions().mode() & 0o077, 0);
        }
    }
}

#[test]
fn overlapping_saves_publish_one_complete_snapshot() {
    let state = tempfile::tempdir().unwrap();
    let p = profile(state.path());
    let initial = wait(|done| p.load(done)).unwrap();
    let candidates = [
        vec![gap("joined", Space::Large), gap("across", Space::Small)],
        vec![gap("joined", Space::Normal), gap("auto", Space::None)],
    ]
    .map(|changes| p.snapshot(initial.revision + 1, changes).unwrap());

    // Start both workers at the compare-and-replace boundary. Neither
    // writer can pick up the other's revision before trying to publish.
    let ready = std::sync::Barrier::new(2);
    let publish = |next: &Snapshot| {
        ready.wait();
        initial.publish(next)
    };
    let results = thread::scope(|scope| {
        let workers = candidates
            .each_ref()
            .map(|next| scope.spawn(move || publish(next)));
        workers.map(|worker| worker.join().unwrap())
    });
    let winner = match results {
        [Ok(()), Err(Error::Conflict(Conflict::Stale))] => &candidates[0],
        [Err(Error::Conflict(Conflict::Stale)), Ok(())] => &candidates[1],
        other => panic!("expected one save and one stale snapshot, got {other:?}"),
    };
    let reopened = wait(|done| profile(state.path()).load(done)).unwrap();
    assert_eq!(reopened.layer, winner.layer);
}

#[test]
fn bad_inputs_never_publish_or_repair_private_data() {
    let project = project();
    let state = tempfile::tempdir().unwrap();
    let p = profile(state.path());
    assert!(Profile::new(state.path().into(), "../other".into()).is_err());
    let (mut ws, initial) = open(project.path(), &p);
    let joined = gap("joined", Space::Large);
    let invalid = Change {
        desired: Value::Weight(Weight::Bold),
        ..joined.clone()
    };
    assert!(initial.set(&ws, invalid, |_| panic!()).is_err());
    assert!(!p.path().exists());
    let saved = save(&mut ws, &initial, &joined);
    let good = fs::read_to_string(p.path()).unwrap();
    for bytes in [
        "{".into(),
        good.replacen("[1,", "[99,", 1),
        good.replace("Layout.work", "Layout.other"),
        good.replace("large", "os.execute()"),
        good.replace("gap", "msg"),
        " ".repeat(65537),
    ] {
        assert_ne!(good, bytes);
        fs::write(p.path(), &bytes).unwrap();
        assert!(wait(|done| p.load(done)).is_err());
        assert!(wait(|done| saved.reset(&joined.key, done)).is_err());
        assert_eq!(fs::read_to_string(p.path()).unwrap(), bytes);
    }
    assert_eq!(row(&ws, &joined).frame.gap, Some(Space::Large));
}

#[cfg(unix)]
#[test]
fn linked_storage_is_refused() {
    let state = tempfile::tempdir().unwrap();
    let p = profile(state.path());
    let target = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(target.path(), p.path().parent().unwrap()).unwrap();
    assert!(wait(|done| p.load(done)).is_err());
    assert!(fs::read_dir(target.path()).unwrap().next().is_none());
}

#[test]
fn pending_write_rechecks_target_on_delivery_and_missing_entry_can_be_reset() {
    let project = project();
    let state = tempfile::tempdir().unwrap();
    let p = profile(state.path());
    let (mut ws, initial) = open(project.path(), &p);
    let joined = gap("joined", Space::Large);
    let pending = wait(|done| initial.set(&ws, joined.clone(), done)).unwrap();
    fs::write(
        project.path().join(FILE),
        LOOKS.replace("looks.layout", "other.layout"),
    )
    .unwrap();
    ws.reload();
    assert!(pending.install(&mut ws).unwrap().is_empty());
    assert_eq!(
        ws.personal_status(&joined.key),
        Some(Err(Conflict::Missing))
    );
    let reset = wait(|done| pending.reset(&joined.key, done)).unwrap();
    reset.install(&mut ws).unwrap();
    assert_eq!(ws.personal_status(&joined.key), None);
}

#[test]
fn inspector_tokens_round_trip_independently_on_one_target() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("mods/card")).unwrap();
    fs::write(
        root.join("main.luau"),
        r#"return mod { view = function() return ui.mount "card" end }"#,
    )
    .unwrap();
    fs::write(
        root.join("mods/card/main.luau"),
        r#"return mod { view = function()
        return ui.row { padding = "small", msg = "open",
            semantic = { action = "card.open", id = "heading" },
            ui.text { weight = "normal", "Heading" } }
    end }"#,
    )
    .unwrap();
    let weight = Change {
        key: Key {
            owner: "card".into(),
            target: SemanticAction {
                action: "card.open".into(),
                id: "heading".into(),
            },
            property: Property::LabelWeight,
        },
        expected: Value::Weight(Weight::Normal),
        desired: Value::Weight(Weight::Semibold),
    };
    let padding = Change {
        key: Key {
            property: Property::Padding,
            ..weight.key.clone()
        },
        expected: Value::Padding(Space::Small),
        desired: Value::Padding(Space::Large),
    };
    let state = tempfile::tempdir().unwrap();
    let p = profile(state.path());
    {
        let (mut ws, empty) = open(root, &p);
        let first = save(&mut ws, &empty, &weight);
        save(&mut ws, &first, &padding);
    }
    let (mut ws, loaded) = open(root, &p);
    let values = |ws: &Workspace| {
        let Node::Stack(stack) = ws.slot("card").unwrap().view().unwrap() else {
            panic!()
        };
        let Node::Text(text) = &stack.children[0] else {
            panic!()
        };
        (text.weight, stack.frame.padding)
    };
    assert_eq!(values(&ws), (Some(Weight::Semibold), Some(Space::Large)));
    wait(|done| loaded.reset(&weight.key, done))
        .unwrap()
        .install(&mut ws)
        .unwrap();
    assert_eq!(values(&ws), (Some(Weight::Normal), Some(Space::Large)));
    assert_eq!(open(root, &p).1.changes(), &[padding]);
}
