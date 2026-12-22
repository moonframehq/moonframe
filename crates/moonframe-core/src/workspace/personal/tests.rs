use {
    super::*,
    crate::{Data, Node, SHELL, ShellReload},
    std::{fs, time::Instant},
    tempfile::TempDir,
};

const PAGE: &str = r#"return mod {
    init = function(previous) return previous or { draft = "new" } end,
    update = function(s, msg) s.draft = msg end,
    view = function(s, app)
        local function card()
            return ui.row {
                semantic = { action = "card.open", id = "heading" }, msg = "open",
                padding = "small", gap = "normal",
                ui.text { weight = "normal", s.draft },
                if app.extra then ui.text("extra") else nil,
            }
        end
        return ui.column {
            ui.text("first"),
            if not app.hide then card() else nil,
            if app.duplicate then card() else nil,
        }
    end,
}"#;

fn project() -> (TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("main.luau"),
        r#"return mod { view = function() return ui.mount("page") end }"#,
    )
    .unwrap();
    for owner in ["page", "peer"] {
        let root = dir.path().join("mods").join(owner);
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("main.luau"), PAGE).unwrap();
    }
    let ws = Workspace::open(dir.path(), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

fn change(property: Property, expected: Value, desired: Value) -> Change {
    Change {
        key: Key {
            owner: "page".into(),
            target: SemanticAction {
                action: "card.open".into(),
                id: "heading".into(),
            },
            property,
        },
        expected,
        desired,
    }
}

fn weight() -> Change {
    change(
        Property::LabelWeight,
        Value::Weight(Weight::Normal),
        Value::Weight(Weight::Semibold),
    )
}

fn padding() -> Change {
    change(
        Property::Padding,
        Value::Padding(Space::Small),
        Value::Padding(Space::Large),
    )
}

fn layer(dir: &TempDir, rev: u64, changes: Vec<Change>) -> Layer {
    Layer::new(dir.path().into(), "test".into(), rev, changes).unwrap()
}

fn card<'a>(ws: &'a Workspace, owner: &str) -> &'a crate::Stack {
    let Node::Stack(page) = ws.slot(owner).unwrap().view().unwrap() else {
        panic!()
    };
    page.children
        .iter()
        .find_map(|child| match child {
            Node::Stack(row) if row.extras.semantic.is_some() => Some(row),
            _ => None,
        })
        .unwrap()
}

fn label<'a>(ws: &'a Workspace, owner: &str) -> (Option<Weight>, &'a str) {
    let Node::Text(text) = &card(ws, owner).children[0] else {
        panic!()
    };
    (text.weight, &text.text)
}

#[test]
fn selective_reset_preserves_work_revisions_and_other_owners() {
    let (dir, mut ws) = project();
    let rev = |ws: &Workspace, owner: &str| ws.slot(owner).unwrap().content_revision().unwrap();
    let (before, peer) = (rev(&ws, "page"), rev(&ws, "peer"));
    let both = layer(&dir, 1, vec![weight(), padding()]);
    let runs = ws.views_run();
    assert_eq!(both.install(&mut ws).unwrap(), ["page"]);
    assert_eq!(runs, ws.views_run());
    assert_ne!(before, rev(&ws, "page"));
    let now = rev(&ws, "page");
    assert!(both.install(&mut ws).unwrap().is_empty());
    assert_eq!(now, rev(&ws, "page"));
    assert_eq!(peer, rev(&ws, "peer"));
    assert_eq!(label(&ws, "peer").0, Some(Weight::Normal));
    assert_eq!(label(&ws, "page").0, Some(Weight::Semibold));
    assert_eq!(ws.personal_baseline(&weight().key), Ok(weight().expected));
    ws.send(SHELL, "page", Data::from("unfinished"));
    assert_eq!(label(&ws, "page"), (Some(Weight::Semibold), "unfinished"));
    layer(&dir, 2, vec![padding()]).install(&mut ws).unwrap();
    assert_eq!(label(&ws, "page"), (Some(Weight::Normal), "unfinished"));
    assert_eq!(card(&ws, "page").frame.padding, Some(Space::Large));
    assert_eq!(ws.personal_status(&weight().key), None);
    assert_eq!(both.install(&mut ws), Err(Conflict::Stale));
    layer(&dir, 3, vec![]).install(&mut ws).unwrap();
    assert_eq!(card(&ws, "page").frame.padding, Some(Space::Small));
    assert_eq!(
        fs::read_to_string(dir.path().join("mods/page/main.luau")).unwrap(),
        PAGE
    );
}

#[test]
fn ambiguity_missing_and_recovery_follow_current_draw() {
    let (dir, mut ws) = project();
    let key = weight().key;
    layer(&dir, 1, vec![weight(), padding()])
        .install(&mut ws)
        .unwrap();
    for (field, conflict) in [
        ("duplicate", Conflict::Ambiguous),
        ("extra", Conflict::Ambiguous),
        ("hide", Conflict::Missing),
    ] {
        ws.set_host(field, Data::Bool(true));
        assert_eq!(ws.personal_status(&key), Some(Err(conflict)));
        if field != "hide" {
            assert_eq!(label(&ws, "page").0, Some(Weight::Normal));
        }
        if field == "extra" {
            assert_eq!(card(&ws, "page").frame.padding, Some(Space::Large));
        }
        ws.set_host(field, Data::Bool(false));
        assert_eq!(ws.personal_status(&key), Some(Ok(())));
    }
    let folder = dir.path().join("mods/page");
    let away = dir.path().join("away");
    fs::rename(&folder, &away).unwrap();
    ws.reload();
    assert_eq!(ws.personal_status(&key), Some(Err(Conflict::Missing)));
    fs::rename(away, folder).unwrap();
    ws.reload();
    assert_eq!(label(&ws, "page").0, Some(Weight::Semibold));
}

#[test]
fn isolated_reload_rebinds_by_identity_and_checks_new_baseline() {
    let (dir, mut ws) = project();
    let path = dir.path().join("mods/page/main.luau");
    let both = layer(&dir, 1, vec![weight(), padding()]);
    both.install(&mut ws).unwrap();
    ws.send(SHELL, "page", Data::from("later"));
    let reordered = PAGE.replace(
        "ui.text(\"first\"),",
        "ui.text(\"before\"), ui.text(\"other\"),",
    );
    let reload = |ws: &mut Workspace, source: &str| {
        fs::write(&path, source).unwrap();
        let job = ws.shell_loader().prepare_edit(&path).unwrap();
        assert_eq!(ws.apply_module_reload(job), ShellReload::Applied);
    };
    reload(&mut ws, &reordered);
    assert_eq!(label(&ws, "page"), (Some(Weight::Semibold), "later"));
    reload(
        &mut ws,
        &reordered.replace("weight = \"normal\"", "weight = \"bold\""),
    );
    assert_eq!(label(&ws, "page"), (Some(Weight::Bold), "later"));
    let conflict = Conflict::Changed(Value::Weight(Weight::Bold));
    assert_eq!(ws.personal_status(&weight().key), Some(Err(conflict)));
    assert_eq!(both.check(&ws, &weight()), Err(conflict));
    let revision = ws.slot("page").unwrap().content_revision();
    assert!(
        layer(&dir, 2, vec![padding()])
            .install(&mut ws)
            .unwrap()
            .is_empty()
    );
    assert_eq!(ws.slot("page").unwrap().content_revision(), revision);
    assert_eq!(card(&ws, "page").frame.padding, Some(Space::Large));
}

#[test]
fn rejects_invalid_or_duplicate_changes_and_partial_views() {
    let (dir, mut ws) = project();
    let invalid = |changes| {
        assert_eq!(
            Layer::new(dir.path().into(), "app".into(), 1, changes),
            Err(Conflict::Invalid)
        );
    };
    invalid(vec![weight(), weight()]);
    invalid(vec![Change {
        desired: padding().desired,
        ..weight()
    }]);
    invalid(vec![Change {
        desired: weight().expected,
        ..weight()
    }]);
    for owner in ["shell", "page#left", "../bad", ""] {
        let mut item = weight();
        item.key.owner = owner.into();
        invalid(vec![item]);
    }
    let list = PAGE.replace("ui.text(\"first\"),",
        r#"ui.list { id = "rows", count = 5, row_height = 20, row = function() return card() end },"#);
    fs::write(dir.path().join("mods/page/main.luau"), list).unwrap();
    ws.reload();
    assert_eq!(
        ws.personal_baseline(&weight().key),
        Err(Conflict::Unsupported)
    );
}

#[test]
#[ignore = "paired local checked-view benchmark"]
fn personal_draw_cost() {
    let (_base_dir, mut base) = project();
    let (dir, mut enabled) = project();
    layer(&dir, 1, vec![padding(), weight()])
        .install(&mut enabled)
        .unwrap();
    let sample = |ws: &mut Workspace| {
        let start = Instant::now();
        for i in 0..100 {
            ws.send(
                SHELL,
                "page",
                Data::from(if i % 2 == 0 {
                    "A"
                } else {
                    "B"
                }),
            );
            std::hint::black_box(ws.slot("page").unwrap().view());
        }
        start.elapsed().as_secs_f64() * 10_000.
    };
    let mut values = [Vec::new(), Vec::new()];
    for round in 0..45 {
        for side in [round % 2, 1 - round % 2] {
            let us = if side == 0 {
                sample(&mut base)
            } else {
                sample(&mut enabled)
            };
            if round >= 5 {
                values[side].push(us);
            }
        }
    }
    assert_eq!(label(&enabled, "page"), (Some(Weight::Semibold), "B"));
    for (name, mut samples) in ["off", "two overrides"].into_iter().zip(values) {
        samples.sort_by(f64::total_cmp);
        eprintln!(
            "{name}: {:.3} median / {:.3} p95 us per update + draw",
            samples[20], samples[37]
        );
    }
}
