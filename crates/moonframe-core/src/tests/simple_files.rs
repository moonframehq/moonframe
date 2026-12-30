//! Exercise the guarded browser through a window, including the virtual rows
//! and the messages exchanged with its private provider session.
use {
    super::*,
    crate::{Acting, Held, Input, ListSource, ListWindow, SharedList, ViewAct, ViewTree},
    std::{sync::Arc, time::Instant},
};

const ROOT: &str = "/home/trip";

struct Browser {
    _user: tempfile::TempDir,
    ws: Workspace,
    owner: String,
}

impl Browser {
    fn open(mode: &str) -> Self {
        let user = tempfile::tempdir().unwrap();
        write(
            user.path(),
            "main.luau",
            &format!(
                r#"local folder = use "folder-window"
return mod {{
    agents = true,
    view = function() return folder {{ id = "files", path = "{ROOT}", mode = "{mode}" }} end,
}}"#
            ),
        );
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let simple = root.join("examples/plugins/folder-browser");
        for file in fs::read_dir(simple.join("components")).unwrap() {
            let file = file.unwrap();
            let name = file.file_name().into_string().unwrap();
            if name.starts_with("folder-") && name.ends_with(".luau") {
                write(
                    user.path(),
                    &format!("components/{name}"),
                    &fs::read_to_string(file.path()).unwrap(),
                );
            }
        }
        let browser = "mods/folder-browser/main.luau";
        write(
            user.path(),
            browser,
            &fs::read_to_string(simple.join(browser)).unwrap(),
        );
        let roots = [root.join("app"), user.path().to_owned()];
        let mut ws = Workspace::open(crate::Roots::new(roots), false);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let (_, owner, msg) = ws
            .take_outbox()
            .into_iter()
            .find(|(to, ..)| to == "folders")
            .unwrap();
        assert_eq!(msg, Data::map([("look", ROOT.into())]));
        Self {
            _user: user,
            ws,
            owner,
        }
    }

    fn out(&mut self) -> Vec<Data> {
        assert!(self.ws.problems().is_empty(), "{:?}", self.ws.problems());
        self.ws
            .take_outbox()
            .into_iter()
            .filter(|(to, ..)| to == "folders")
            .map(|(_, from, msg)| {
                assert_eq!(from, self.owner);
                msg
            })
            .collect()
    }

    fn act(&mut self, msg: impl Into<Data>) -> Vec<Data> {
        self.ws.send(&self.owner, &self.owner, msg.into());
        self.out()
    }

    fn hear(&mut self, msg: Data) -> Vec<Data> {
        self.ws.send("provider:folders", &self.owner, msg);
        self.out()
    }

    fn list(&mut self, path: &str, revision: i64, entries: Data) -> Vec<Data> {
        let dir = Data::map([("revision", revision.into()), ("entries", entries)]);
        let fs = Data::map([
            ("path", path.into()),
            ("directories", Data::map([(path, dir)])),
        ]);
        self.hear(Data::map([
            ("root", ROOT.into()),
            ("folder", fs),
            ("editable", true.into()),
        ]))
    }
}

#[derive(Debug)]
struct Files;

impl ListSource for Files {
    fn len(&self) -> usize {
        100_000
    }

    fn revision(&self) -> u64 {
        1
    }

    fn get(&self, i: usize) -> Option<Data> {
        (i < self.len()).then(|| {
            Data::map([
                ("name", format!("{i}.txt").into()),
                ("path", format!("{ROOT}/{i}.txt").into()),
                ("dir", false.into()),
            ])
        })
    }
}

#[test]
#[ignore = "manual timing of selection and view rebuild with 100,000 files"]
fn selection_cost() {
    for (mode, id, count) in [
        ("columns", "column-1", 20),
        ("list", "folder-list", 20),
        ("grid", "folder-grid", 4),
    ] {
        let mut b = Browser::open(mode);
        b.ws.set_list_window(&b.owner, id, ListWindow {
            start: 0,
            len: count,
        });
        b.list(ROOT, 1, Data::VirtualList(SharedList::new(Arc::new(Files))));
        assert!(b.ws.list(&b.owner, id).is_some());
        b.act("next");
        let mut times = Vec::new();
        for _ in 0..100 {
            for key in ["next", "previous"] {
                let start = Instant::now();
                let asked = b.act(key);
                times.push(start.elapsed());
                assert!(asked[0].get("preview").is_some());
            }
        }
        times.sort_unstable();
        eprintln!(
            "{mode} median {:?}, p95 {:?}",
            times[times.len() / 2],
            times[times.len() * 95 / 100]
        );
    }
}

const PHOTOS: &str = "/home/trip/photos";
const BUDGET: &str = "/home/trip/budget.csv";

impl Browser {
    fn populated(mode: &str) -> Self {
        let mut browser = Self::open(mode);
        browser.show_root(1);
        browser
    }

    fn show_root(&mut self, rev: i64) -> Vec<Data> {
        let entries = [("photos", true), ("budget.csv", false), ("map.txt", false)]
            .into_iter()
            .map(|(name, dir)| {
                Data::map([
                    ("path", format!("{ROOT}/{name}").into()),
                    ("name", name.into()),
                    ("dir", dir.into()),
                    ("size_label", "52 KB".into()),
                    ("modified_label", "Today".into()),
                    ("kind", "File".into()),
                ])
            })
            .collect();
        self.list(ROOT, rev, Data::List(entries))
    }

    fn tree(&self) -> ViewTree {
        self.ws
            .view_tree(&self.owner, &|_| true, &|_, _| None)
            .unwrap()
    }

    fn target(&self, name: &str, act: ViewAct) -> Acting {
        let tree = self.tree();
        let node = tree
            .nodes
            .iter()
            .find(|n| {
                (n.name == name || n.name.starts_with(&format!("{name} ")))
                    && if matches!(act, ViewAct::Fill(_)) {
                        n.role == "textbox"
                    } else {
                        n.local_message
                    }
            })
            .unwrap_or_else(|| panic!("no {name} in {}", tree.lines()));
        self.ws
            .view_act(&self.owner, &|_| true, &node.reference, &act)
            .unwrap()
    }

    fn click(&mut self, name: &str) -> Vec<Data> {
        let Acting::Send { owner, action } = self.target(name, ViewAct::Click) else {
            panic!("{name}")
        };
        assert_eq!(owner, self.owner);
        self.ws.dispatch_press(&owner, &action);
        self.out()
    }

    fn fill(&mut self, label: &str, value: &str) -> Vec<Data> {
        let Acting::Fill {
            owner,
            change: Some(msg),
            text,
            ..
        } = self.target(label, ViewAct::Fill(value.to_owned()))
        else {
            panic!("{label}")
        };
        assert_eq!(owner, self.owner);
        self.act(Input::message(&msg, &text))
    }
}

#[test]
fn changing_views_and_sorting_use_the_same_listing() {
    let mut b = Browser::populated("columns");
    assert_eq!(b.click("List")[0].get("open_dir"), Some(&ROOT.into()));
    assert!(format!("{:?}", b.ws.list(&b.owner, "folder-list").unwrap().rows).contains("52 KB"));
    let sort = b.click("Size");
    assert_eq!(sort[0].get("sort"), Some(&"size".into()));
    assert_eq!(
        b.click("Reverse Sort Order")[0].get("descending"),
        Some(&true.into())
    );
    assert_eq!(b.fill("Filter by name", "bud"), [Data::map([(
        "filter",
        "bud".into()
    )])]);
    b.list(ROOT, 2, Data::List(vec![]));
    assert!(b.tree().lines().contains("No matching items"));
    assert_eq!(b.click("Clear Filter")[0].get("filter"), Some(&"".into()));
    b.show_root(3);
    b.click("Grid");
    assert_eq!(
        b.click("budget.csv")[0].get("preview"),
        Some(&BUDGET.into())
    );
    let tiles = b.act(Data::map([
        ("tiles", 2.into()),
        ("first", 1.into()),
        ("last", 2.into()),
    ]));
    // The range callback also fires for pixel offsets within the same rows.
    assert!(
        b.act(Data::map([
            ("tiles", 2.into()),
            ("first", 1.into()),
            ("last", 2.into()),
            ("y", 5.into()),
        ]))
        .is_empty()
    );
    let request = tiles[0].get("thumbs").unwrap();
    assert_eq!(request.get("last"), Some(&4.into()));
    assert_eq!(request.get("revision"), Some(&3.into()));
    let changed = b.show_root(4);
    assert!(changed.iter().any(|m| {
        m.get("thumbs")
            .is_some_and(|v| v.get("first").is_some() && v.get("revision") == Some(&4.into()))
    }));
    b.click("Columns");
    assert!(b.ws.list(&b.owner, "column-1").is_some());
}

#[test]
fn back_forward_and_tabs_keep_independent_folders_and_filters() {
    let mut b = Browser::populated("list");
    assert_eq!(b.click("photos")[0].get("preview"), Some(&PHOTOS.into()));
    assert_eq!(
        b.click("Open Folder")[0].get("open_dir"),
        Some(&PHOTOS.into())
    );
    b.list(PHOTOS, 2, Data::List(vec![]));
    assert_eq!(b.click("Back")[0].get("open_dir"), Some(&ROOT.into()));
    b.show_root(3);
    assert_eq!(b.click("Forward")[0].get("open_dir"), Some(&PHOTOS.into()));
    b.list(PHOTOS, 4, Data::List(vec![]));
    b.fill("Filter by name", "beach");
    b.click("Grid");
    let tab = b.click("New Tab");
    assert_eq!(tab[0].get("filter"), Some(&"".into()));
    b.click("List");
    b.click("Enclosing Folder");
    b.show_root(5);
    let restored = b.click(PHOTOS);
    assert_eq!(restored[0].get("open_dir"), Some(&PHOTOS.into()));
    assert_eq!(restored[0].get("filter"), Some(&"beach".into()));
    b.list(PHOTOS, 6, Data::List(vec![]));
    assert_eq!(b.click("Close Tab")[0].get("open_dir"), Some(&ROOT.into()));
    b.show_root(7);
    assert!(b.ws.list(&b.owner, "folder-list").is_some());
    assert!(!b.tree().lines().contains("Close Tab"));
}

#[test]
fn held_keys_extend_selection_and_stale_clicks_are_ignored() {
    let mut b = Browser::populated("list");
    b.click("budget.csv");
    let Acting::Send {
        action: Action::Send { msg, .. },
        ..
    } = b.target("map.txt", ViewAct::Click)
    else {
        panic!()
    };
    b.act(
        Held {
            shift: true,
            ..Held::default()
        }
        .added_to(&msg),
    );
    let tree = b.tree().lines();
    assert!(
        tree.contains("2 selected") && tree.contains("Copy Paths"),
        "{tree}"
    );
    assert!(b.act("rename").is_empty());
    assert!(b.act("open").is_empty());
    b.act(
        Held {
            cmd: true,
            ..Held::default()
        }
        .added_to(&msg),
    );
    assert!(b.tree().lines().contains("1 selected"));
    b.list(ROOT, 2, Data::List(vec![]));
    assert!(b.act(msg).is_empty());
    assert!(!b.tree().lines().contains("Copy Path"));
}

#[test]
fn edits_review_native_names_and_send_only_the_review_ticket() {
    let mut b = Browser::populated("list");
    b.click("budget.csv");
    assert!(b.click("Rename").is_empty());
    b.fill("Name", "plans.csv");
    assert_eq!(b.click("Review"), [Data::map([
        ("prepare", "rename".into()),
        ("index", 2.into()),
        ("revision", 1.into()),
        ("name", "plans.csv".into())
    ])]);
    let review = Data::map([
        ("review", 42.into()),
        ("action", "rename".into()),
        ("directory", ROOT.into()),
        ("from", "budget.csv".into()),
        ("name", "plans.csv".into()),
    ]);
    b.hear(review.clone());
    let tree = b.tree().lines();
    assert!(tree.contains(ROOT) && tree.contains("plans.csv"), "{tree}");
    assert!(b.act(Data::map([("confirm", 43.into())])).is_empty());
    assert_eq!(b.click("Rename Item"), [Data::map([(
        "confirm",
        42.into()
    )])]);
    assert!(b.act(Data::map([("confirm", 42.into())])).is_empty());
    assert!(b.act("cancel").is_empty());
    b.hear(Data::map([
        ("changed", "plans.csv".into()),
        ("undoable", true.into()),
    ]));
    assert_eq!(
        b.click("Undo Last Rename")[0].get("prepare"),
        Some(&"undo".into())
    );
    b.hear(Data::map([("change_error", "The file moved".into())]));
    assert!(b.tree().lines().contains("The file moved"));
    b.click("Dismiss");
    b.click("New Folder");
    b.fill("Name", "August");
    assert_eq!(b.click("Review"), [Data::map([
        ("prepare", "folder".into()),
        ("name", "August".into()),
        ("revision", 1.into())
    ])]);
    assert_eq!(b.click("Cancel"), [Data::map([(
        "cancel_change",
        true.into()
    )])]);
    b.hear(review);
    assert!(!b.tree().lines().contains("Rename Item"));
    let state = b.ws.slot(&b.owner).unwrap().state().unwrap();
    assert!(!format!("{state:?}").contains("plans.csv"));
}

#[test]
fn a_mount_cannot_prepare_or_confirm_and_navigation_outside_is_read_only() {
    let mut b = Browser::populated("list");
    b.click("Enclosing Folder");
    b.list("/home", 2, Data::List(vec![]));
    assert!(!b.tree().lines().contains("New Folder"));
    assert!(b.act("folder").is_empty());
    b.ws.send("shell", &b.owner, Data::map([("confirm", 1.into())]));
    assert!(b.ws.take_outbox().is_empty());
    assert!(
        b.ws.problems()
            .iter()
            .any(|(_, e)| e.to_string().contains("guarded"))
    );
}

#[test]
fn the_inspector_stays_private_and_tracks_the_selection() {
    let mut b = Browser::populated("grid");
    b.click("budget.csv");
    b.act(Data::map([
        ("measured", true.into()),
        ("width", 410.into()),
    ]));
    let dir = Data::map([
        ("revision", 1.into()),
        (
            "entries",
            Data::List(vec![Data::map([
                ("name", "budget.csv".into()),
                ("path", BUDGET.into()),
                ("dir", false.into()),
            ])]),
        ),
    ]);
    let preview = Data::map([
        ("path", BUDGET.into()),
        ("name", "budget.csv".into()),
        ("preview_kind", "text".into()),
        ("text", "Personal expenses".into()),
    ]);
    let fs = Data::map([
        ("path", ROOT.into()),
        ("directories", Data::map([(ROOT, dir)])),
        ("preview", preview),
    ]);
    b.hear(Data::map([("root", ROOT.into()), ("folder", fs)]));
    assert!(b.tree().lines().contains("Personal expenses"));
    assert!(b.ws.agent_view(&b.owner).is_err());
    let state = b.ws.slot(&b.owner).unwrap().state().unwrap();
    assert!(!format!("{state:?}").contains("Personal expenses"));
    assert_eq!(
        b.click("Back to Files")[0].get("preview"),
        Some(&false.into())
    );
    assert!(!b.tree().lines().contains("Personal expenses"));
    assert_eq!(
        b.click("Toggle Preview")[0].get("preview"),
        Some(&BUDGET.into())
    );
}

#[test]
fn a_new_listing_invalidates_the_pending_name() {
    let mut b = Browser::populated("list");
    b.click("budget.csv");
    b.click("Rename");
    b.fill("Name", "new.csv");
    b.show_root(2);
    assert_eq!(b.click("Review"), [Data::map([(
        "cancel_change",
        true.into()
    )])]);
    assert!(b.tree().lines().contains("The listing changed"));
}
