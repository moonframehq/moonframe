//! Standalone received windows, local file names and a controlled parent.
use {
    super::*,
    crate::{Acting, AppLayer, Roots, ViewAct, ViewTree, entries::Entries},
};

const STARTER: &str = include_str!("../../../../apps/simple/templates/shelf.luau");
const WINDOW: &str = "window-1#shown";
const LOCAL: &str = "window-1#shown/desktop-shelf#field";
const RECEIVED: &str = "received:starter#shown/desktop-shelf#field";

fn fixture(source: &str, confined: bool, memory: &Memory) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let name = if confined {
        "received:starter"
    } else {
        "window-1"
    };
    write(
        user.path(),
        "main.luau",
        &format!(
            r#"return mod {{ view = function() return ui.mount {{ "{name}", id = "shown" }} end }}"#
        ),
    );
    let entries = Entries::default();
    if confined {
        let copy = user.path().join("copy");
        write(&copy, "main.luau", source);
        entries.add_received("starter", copy).unwrap();
    } else {
        write(user.path(), "mods/window-1/main.luau", source);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: vec![],
        }),
        None,
        user.path().to_owned(),
    );
    let ws = Workspace::open_for_window(
        entries.apply(roots),
        false,
        Some(Box::new(memory.clone())),
        Default::default(),
    );
    tree(&ws);
    (user, ws)
}

fn shelf(ws: &Workspace) -> &'static str {
    if ws.slot(RECEIVED).is_some() {
        RECEIVED
    } else {
        LOCAL
    }
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let name = shelf(ws);
    assert_eq!(broken(ws, name), "");
    ws.view_tree(name, &|_| true, &|_, _| None).unwrap()
}

fn control(ws: &Workspace, label: &str) -> Action {
    let view = tree(ws);
    let node = view
        .nodes
        .iter()
        .find(|node| node.local_message && node.name == label)
        .unwrap_or_else(|| panic!("no {label} in {}", view.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(shelf(ws), &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("{label} takes no click")
    };
    assert_eq!(owner, shelf(ws));
    action
}

fn click(ws: &mut Workspace, label: &str) {
    let action = control(ws, label);
    ws.dispatch(shelf(ws), &action);
    tree(ws);
}

fn quiet(ws: &mut Workspace) {
    assert!(
        ws.take_requests()
            .iter()
            .all(|(owner, _)| !owner.contains("desktop-shelf"))
    );
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, owner, _)| !owner.contains("desktop-shelf"))
    );
}

#[test]
fn confined_starter_collects_reads_and_makes_tasks() {
    let (_dir, mut ws) = fixture(STARTER, true, &Memory::default());
    let text = tree(&ws).lines();
    assert!(
        !text.contains("Add files") && text.contains("Dawn sound walk"),
        "{text}"
    );
    click(&mut ws, "Collect");
    click(&mut ws, "Prefer Reading list");
    click(&mut ws, "Send to Reading list");
    assert!(tree(&ws).lines().contains("Bring the windscreen"));
    click(&mut ws, "Mark read");
    click(&mut ws, "Shelf");
    click(&mut ws, "Bird count");
    click(&mut ws, "Collect → Reading list");
    let text = tree(&ws).lines();
    assert!(
        text.contains("terns") && text.contains("Dawn sound walk"),
        "{text}"
    );
    click(&mut ws, "View source");
    click(&mut ws, "Make task");
    click(&mut ws, "Send to Tasks");
    click(&mut ws, "Complete task");
    click(&mut ws, "Reading list");
    click(&mut ws, "Dawn sound walk");
    click(&mut ws, "Mark unread");
    click(&mut ws, "Tasks");
    click(&mut ws, "Reopen task");
    click(&mut ws, "History");
    assert!(tree(&ws).lines().contains("Make task → Tasks"));
    quiet(&mut ws);
}

fn saved(ws: &Workspace, id: &str) -> Data {
    ws.slot(id).unwrap().state().unwrap().unwrap()
}

#[test]
fn pins_preferences_and_handoffs_survive_restart_and_revoke_withdraws_links() {
    let memory = Memory::default();
    let (_dir, mut ws) = fixture(STARTER, false, &memory);
    click(&mut ws, "South pier.wav");
    click(&mut ws, "Pin");
    click(&mut ws, "Collect");
    assert!(!tree(&ws).lines().contains("Send to Reading list"));
    click(&mut ws, "Prefer Board");
    click(&mut ws, "Cancel");
    click(&mut ws, "Collect → Board");
    click(&mut ws, "View source");
    click(&mut ws, "Revoke");
    click(&mut ws, "Cancel");
    ws.flush();
    drop(ws);
    let (_dir, mut ws) = fixture(STARTER, false, &memory);
    let text = tree(&ws).lines();
    assert!(
        text.contains("Unpin") && text.contains("Collect → Board"),
        "{text}"
    );
    click(&mut ws, "Board");
    assert!(tree(&ws).lines().contains("Field recording"));
    click(&mut ws, "View source");
    click(&mut ws, "Choose another for Collect");
    click(&mut ws, "Ask each time");
    click(&mut ws, "Cancel");
    click(&mut ws, "Revoke");
    click(&mut ws, "Confirm revoke");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Revoked") && !text.contains("Collect") && !text.contains("Field recording"),
        "{text}"
    );
    click(&mut ws, "Board");
    assert!(!tree(&ws).lines().contains("South pier"));
    click(&mut ws, "Shelf");
    click(&mut ws, "Remove");
    click(&mut ws, "Confirm removal");
    click(&mut ws, "Contact sheet.png");
    let text = tree(&ws).lines();
    assert!(
        !text.contains("South pier") && !text.contains("Collect") && !text.contains("Revoke"),
        "{text}"
    );
    ws.flush();
    drop(ws);
    let (_dir, mut ws) = fixture(STARTER, false, &memory);
    assert!(!tree(&ws).lines().contains("South pier"));
    click(&mut ws, "History");
    assert!(tree(&ws).lines().contains("Removed"));
    quiet(&mut ws);
}

#[test]
fn picks_and_drops_stay_in_the_guarded_instance_and_never_store_paths() {
    let memory = Memory::default();
    let (_dir, mut ws) = fixture(STARTER, false, &memory);
    quiet(&mut ws);
    click(&mut ws, "Add files");
    let pick = ws
        .take_requests()
        .into_iter()
        .find_map(|(owner, r)| match r {
            crate::Request::Pick(pick) if owner == LOCAL => Some(pick),
            _ => None,
        })
        .unwrap();
    assert_eq!(pick.kind, crate::PickKind::Open);
    assert!(pick.multiple);
    let reply = pick.answer(Some(vec![
        "/private/Secret.wav".into(),
        "/a/../invalid.pdf".into(),
        "https://example.com/remote.txt".into(),
    ]));
    ws.send("app:pick", LOCAL, reply.clone());
    let text = tree(&ws).lines();
    assert!(
        text.contains("Secret.wav")
            && !text.contains("invalid.pdf")
            && !text.contains("remote.txt"),
        "{text}"
    );
    click(&mut ws, "Pin");
    click(&mut ws, "Collect");
    click(&mut ws, "Send to Board");
    assert!(tree(&ws).lines().contains("Secret.wav"));
    click(&mut ws, "View source");
    click(&mut ws, "Remove");
    click(&mut ws, "Confirm removal");
    ws.send("app:pick", LOCAL, reply);
    assert!(!tree(&ws).lines().contains("Secret.wav"));
    ws.send(
        LOCAL,
        LOCAL,
        Data::map([
            ("dropped", true.into()),
            ("paths", Data::List(vec![r"C:\private\Draft.md".into()])),
        ]),
    );
    click(&mut ws, "Make task");
    click(&mut ws, "Send to Tasks");
    click(&mut ws, "Complete task");
    assert!(tree(&ws).lines().contains("Draft.md"));
    assert!(!format!("{:?}", ws.slot(LOCAL).unwrap().view()).contains("private\\"));
    click(&mut ws, "History");
    assert!(!tree(&ws).lines().contains("Secret.wav"));
    quiet(&mut ws);
    ws.flush();
    let persisted = format!("{:?} {:?}", saved(&ws, LOCAL), memory.0.borrow().0);
    for secret in [
        "Secret.wav",
        "Draft.md",
        "/private/",
        "invalid.pdf",
        "+1",
        "+2",
    ] {
        assert!(!persisted.contains(secret), "{secret} escaped into state");
    }
    drop(ws);
    let (_dir, mut ws) = fixture(STARTER, false, &memory);
    assert!(!tree(&ws).lines().contains("Draft.md"));
    click(&mut ws, "Tasks");
    assert!(tree(&ws).lines().contains("Use Make task"));
}

const HOST: &str = r#"
local shelf = use "desktop-shelf"
return mod {
    guarded = true, saved = false,
    init = function() return { count = 0 } end,
    update = function(state, msg)
        if type(msg) == "table" then state.count += 1 state.last = msg else state.mode = msg end
    end,
    view = function(state)
        local mode = state.mode
        local item = { id = if mode == "unsafe" then "/bad" else "wave", kind = "audio",
            label = "Pacific.wav", revision = "r1", state = if mode == "expired" then "expired" else "active",
            representations = { "audio/wav" }, path = "/secret/file", grant = "private-permit",
            command = "open", msg = { op = "deliver" } }
        local player = { id = "studio", generation = if mode == "new" then "g2" else "g1", enabled = true,
            title = "Studio", command = "launch", to = "app:open" }
        return shelf { id = "field", backend = {
            scope = if mode == "switch" then "other" else "session", online = mode ~= "offline",
            actions = if mode == "read" then {} else { invoke = true, pin = true, remove = true, revoke = true },
            items = if mode == "duplicate" then { item, item } else { item },
            offers = {
                { action = if mode == "bad" then "shell" else "play", kind = "audio", representation = "audio/wav",
                  receivers = { player, { id = "muted", title = "Disabled", generation = "g1", enabled = false } } },
                { action = "edit", kind = "audio", representation = "audio/mpeg", receivers = { player } },
                { action = "preview", kind = "image", representation = "audio/wav", receivers = { player } },
            },
        } }
    end,
}
"#;

fn count(ws: &Workspace) -> f64 {
    saved(ws, WINDOW).get("count").unwrap().as_f64().unwrap()
}

#[test]
fn controlled_click_only_requests_the_exact_enabled_offer_without_authority() {
    let (_dir, mut ws) = fixture(HOST, false, &Memory::default());
    let text = tree(&ws).lines();
    assert!(
        !text.contains("Add files") && !text.contains("Edit") && !text.contains("Preview"),
        "{text}"
    );
    click(&mut ws, "Play");
    assert!(!tree(&ws).lines().contains("Disabled"));
    click(&mut ws, "Prefer Studio");
    assert_eq!(count(&ws), 0.);
    let action = control(&ws, "Send to Studio");
    ws.dispatch(LOCAL, &action);
    ws.dispatch(LOCAL, &action);
    assert_eq!(count(&ws), 1.);
    let expected = Data::map([(
        "shelf",
        Data::map([
            ("workspace", "field".into()),
            ("scope", "session".into()),
            ("kind", "invoke".into()),
            ("item", "wave".into()),
            ("revision", "r1".into()),
            ("action", "play".into()),
            ("representation", "audio/wav".into()),
            ("receiver", "studio".into()),
            ("generation", "g1".into()),
        ]),
    )]);
    assert_eq!(saved(&ws, WINDOW).get("last"), Some(&expected));
    assert!(tree(&ws).lines().contains("Requested"));
    click(&mut ws, "Play → Studio");
    click(&mut ws, "Pin");
    assert_eq!(
        saved(&ws, WINDOW)
            .get("last")
            .unwrap()
            .get("shelf")
            .unwrap()
            .get("pinned"),
        Some(&true.into())
    );
    click(&mut ws, "Revoke");
    click(&mut ws, "Cancel");
    click(&mut ws, "Remove");
    assert_eq!(count(&ws), 3.);
    click(&mut ws, "Confirm removal");
    click(&mut ws, "Revoke");
    click(&mut ws, "Confirm revoke");
    assert_eq!(count(&ws), 5.);
    assert!(tree(&ws).lines().contains("Pacific.wav"));
    assert_eq!(saved(&ws, LOCAL), Data::map([("controlled", true.into())]));
    let view = format!("{:?}", ws.slot(LOCAL).unwrap().view());
    for secret in ["/secret/file", "private-permit", "app:open", "launch"] {
        assert!(!view.contains(secret), "{secret}");
    }
    quiet(&mut ws);
}

#[test]
fn changing_the_snapshot_invalidates_controls_and_rechecks_the_destination() {
    let (_dir, mut ws) = fixture(HOST, false, &Memory::default());
    click(&mut ws, "Play");
    click(&mut ws, "Prefer Studio");
    let action = control(&ws, "Send to Studio");
    let Action::Send {
        msg: Data::Map(fields),
        ..
    } = &action
    else {
        panic!()
    };
    let mut forged = fields.clone();
    forged.insert("receiver".into(), "muted".into());
    ws.send(LOCAL, LOCAL, Data::Map(forged));
    let stale = control(&ws, "Send to Studio");
    for mode in [
        "new",
        "switch",
        "expired",
        "offline",
        "read",
        "unsafe",
        "duplicate",
        "bad",
    ] {
        ws.send(WINDOW, WINDOW, mode.into());
        ws.dispatch(LOCAL, &stale);
        let text = tree(&ws).lines();
        assert!(
            !text.contains("Play → Studio") && !text.contains("Send to Studio"),
            "{mode}: {text}"
        );
        if !matches!(mode, "new" | "switch") {
            assert!(!text.contains("Play"), "{mode}: {text}");
        }
        assert_eq!(count(&ws), 0.);
    }
    quiet(&mut ws);
    ws.send(WINDOW, WINDOW, "ready".into());
    click(&mut ws, "Play");
    let Action::Send { msg, .. } = control(&ws, "Send to Studio") else {
        panic!()
    };
    ws.send(WINDOW, LOCAL, msg);
    assert_eq!(count(&ws), 0.);
    assert!(
        ws.problems()
            .iter()
            .any(|(name, e)| *name == WINDOW && e.to_string().contains("guarded"))
    );
}

const MANY: &str = r#"
local shelf = use "desktop-shelf"
return mod {
    init = function() return { revision = "one" } end,
    update = function(state, msg) state.revision = msg end,
    view = function(state)
        local items = {}
        for i = 1, 256 do
            items[i] = { id = `n{i}`, label = `Note {i}`, kind = "note", text = `Contents {i}`, revision = state.revision }
        end
        return shelf { id = "field", items = items }
    end,
}
"#;

#[test]
fn windowed_cards_in_compact_layout_and_a_new_revision_cannot_replace_a_delivery() {
    let (_dir, mut ws) = fixture(MANY, false, &Memory::default());
    ws.send(
        LOCAL,
        LOCAL,
        Data::map([("measured", true.into()), ("width", 380.into())]),
    );
    click(&mut ws, "All items");
    ws.set_list_window(LOCAL, "shelf-cards", crate::ListWindow {
        start: 240,
        len: 16,
    });
    let text = tree(&ws).lines();
    assert!(
        text.contains("Note 256") && !text.contains("Note 110"),
        "{text}"
    );
    click(&mut ws, "Note 256");
    click(&mut ws, "Collect");
    click(&mut ws, "Send to Board");
    assert!(tree(&ws).lines().contains("Contents 256"));
    ws.send(WINDOW, WINDOW, "two".into());
    let text = tree(&ws).lines();
    assert!(
        text.contains("Collect a shelf item") && !text.contains("Contents 256"),
        "{text}"
    );
    let before = ws.slot(LOCAL).unwrap().content_revision().unwrap();
    ws.set_host("unrelated", 17.into());
    assert_eq!(ws.slot(LOCAL).unwrap().content_revision().unwrap(), before);
    quiet(&mut ws);
}

/// Run with cargo test --locked --release -p moonframe-core --lib -- simple_shelf::shelf_cost --ignored --nocapture
#[test]
#[ignore = "manual release benchmark for a full shelf with 16 visible cards"]
fn shelf_cost() {
    let (_dir, mut ws) = fixture(MANY, true, &Memory::default());
    ws.set_list_window(RECEIVED, "shelf-cards", crate::ListWindow {
        start: 0,
        len: 16,
    });
    let mut samples = Vec::new();
    for round in 0..110 {
        let id = if round % 2 == 0 {
            16
        } else {
            1
        };
        let action = control(&ws, &format!("Note {id}"));
        let start = std::time::Instant::now();
        ws.dispatch(RECEIVED, &action);
        if round >= 10 {
            samples.push(start.elapsed());
        }
        assert!(tree(&ws).lines().contains(&format!("Contents {id}")));
    }
    samples.sort();
    println!(
        "256 cards, 16 visible, selection p50 {:?}, p95 {:?}",
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100]
    );
}
