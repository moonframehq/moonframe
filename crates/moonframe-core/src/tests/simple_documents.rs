//! Drive the actual activity, including row clicks and the prose field's
//! change/key messages. The native side of this protocol has its own file tests.
use {
    super::{
        plugin_packages::{Opened, data, sent, simple, tell},
        *,
    },
    crate::{Acting, Input, ListWindow, ViewAct, ViewTree, WindowState},
    serde_json::{Value, json},
};

const SHOWN: &str = "documents#shown";

fn opened() -> Opened {
    let (user, mut ws) = simple("documents");
    assert!(sent(&mut ws, "library").is_empty());
    tell(&mut ws, SHELL, SHELL, json!({"activity":"documents"}));
    request(&mut ws, json!({"watch":true}));
    assert!(tree(&ws).lines().contains("Opening documents"));
    (user, ws)
}

#[test]
fn save_errors_survive_refresh_and_the_watch_ends_with_the_activity() {
    let (_user, mut ws) = opened();
    let mut draft = library();
    draft["save_error"] = "Saving failed, retrying".into();
    publish(&mut ws, &draft);
    assert!(tree(&ws).lines().contains("Saving failed"));
    publish(&mut ws, &library());
    assert!(!tree(&ws).lines().contains("Saving failed"));
    ws.set_window(WindowState {
        hidden: true,
        ..WindowState::default()
    });
    assert_eq!(sent(&mut ws, "library"), [data(json!({"watch":false}))]);
    ws.set_window(WindowState::default());
    request(&mut ws, json!({"watch":true}));
    tell(&mut ws, SHELL, SHELL, json!({"activity":false}));
    assert!(
        ws.take_outbox()
            .into_iter()
            .any(|(to, from, msg)| to == "library"
                && from == "documents#shown/documents-presence#screen"
                && msg == data(json!({"watch":false})))
    );
    tell(&mut ws, SHELL, SHELL, json!({"activity":"documents"}));
    request(&mut ws, json!({"watch":true}));
}

fn row(id: &str, title: &str, favorite: bool, trashed: bool) -> Value {
    json!({
        "id":id, "title":title, "excerpt":format!("Notes for {title}"),
        "modified":"Today", "words":4, "favorite":favorite, "trashed":trashed,
    })
}

fn library() -> Value {
    json!({
        "documents":[
            row("Draft","Rail maps",false,false),
            row("Trip","Hiking",true,false),
            row("Old","Cancelled plan",false,true)
        ],
        "current":{"id":"Draft","opened":"day-1","text":"# Rail maps","trashed":false},
        "folder":"/private/documents", "hidden":0
    })
}

fn publish(ws: &mut Workspace, library: &Value) {
    tell(ws, "provider:library", SHOWN, json!({"library":library}));
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(SHOWN, &|_| true, &|_, _| None).unwrap()
}

#[track_caller]
fn request(ws: &mut Workspace, expected: Value) {
    let requests: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "library")
        .collect();
    assert_eq!(requests, [("library".into(), SHOWN.into(), data(expected))]);
}

#[track_caller]
fn act(ws: &mut Workspace, label: &str, action: ViewAct) {
    let view = tree(ws);
    let node = view
        .nodes
        .iter()
        .filter(|node| {
            (if action == ViewAct::Click {
                node.local_message
            } else {
                node.role == "textbox"
            }) && (node.name == label || node.name.starts_with(&format!("{label} ")))
        })
        .min_by_key(|node| node.name.len())
        .unwrap_or_else(|| panic!("missing {label} in {}", view.lines()));
    let acting = ws
        .view_act(SHOWN, &|_| true, &node.reference, &action)
        .unwrap();
    match acting {
        Acting::Send { owner, action } => {
            ws.dispatch(&owner, &action);
        },
        Acting::Fill {
            owner,
            change: Some(msg),
            text,
            to: None,
            ..
        }
        | Acting::FieldKey {
            owner,
            msg: Some(msg),
            value: text,
            to: None,
            ..
        } => {
            ws.send(&owner, &owner, Input::message(&msg, &text));
        },
        other => panic!("{other:?}"),
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[track_caller]
fn click(ws: &mut Workspace, label: &str) {
    act(ws, label, ViewAct::Click);
}

#[test]
fn search_favorites_and_trash_filter_and_open_real_rows() {
    let (_user, mut ws) = opened();
    let mut docs = library();
    publish(&mut ws, &docs);
    let list = tree(&ws).lines();
    assert!(
        list.contains("Hiking") && !list.contains("Cancelled plan"),
        "{list}"
    );
    act(
        &mut ws,
        "Search documents",
        ViewAct::Fill("FOR RAIL".into()),
    );
    assert!(!tree(&ws).lines().contains("Hiking"));
    act(&mut ws, "Search documents", ViewAct::Fill("[".into()));
    assert!(tree(&ws).lines().contains("No matches"));
    act(&mut ws, "Search documents", ViewAct::Press("escape".into()));
    assert!(tree(&ws).lines().contains("Hiking"));
    click(&mut ws, "Favorites");
    assert!(
        !tree(&ws)
            .nodes
            .iter()
            .any(|node| node.name.starts_with("Rail maps"))
    );
    click(&mut ws, "Hiking");
    request(&mut ws, json!({"open":"Trip","trashed":false}));
    docs["current"] = json!({"id":"Trip","opened":"day-2","text":"# Hiking","trashed":false});
    publish(&mut ws, &docs);
    click(&mut ws, "Remove from Favorites");
    request(&mut ws, json!({"favorite":"Trip"}));
    docs["documents"][1]["favorite"] = json!(false);
    publish(&mut ws, &docs);
    assert!(tree(&ws).lines().contains("No favorites yet"));
    click(&mut ws, "Add to Favorites");
    request(&mut ws, json!({"favorite":"Trip"}));
    click(&mut ws, "Move to Trash");
    request(&mut ws, json!({"trash":"Trip"}));
    click(&mut ws, "Trash");
    click(&mut ws, "Cancelled plan");
    request(&mut ws, json!({"open":"Old","trashed":true}));
    docs["current"] = json!({"id":"Old","opened":"day-3","text":"# Cancelled plan","trashed":true});
    publish(&mut ws, &docs);
    assert!(!tree(&ws).lines().contains("Start writing"));
    click(&mut ws, "Delete forever");
    click(&mut ws, "Cancel");
    assert!(sent(&mut ws, "library").is_empty());
    click(&mut ws, "Restore");
    request(&mut ws, json!({"restore":"Old"}));
    docs["documents"][2]["trashed"] = json!(false);
    docs["current"]["trashed"] = json!(false);
    publish(&mut ws, &docs);
    click(&mut ws, "Move to Trash");
    request(&mut ws, json!({"trash":"Old"}));
    docs["documents"][2]["trashed"] = json!(true);
    docs["current"]["trashed"] = json!(true);
    publish(&mut ws, &docs);
    click(&mut ws, "Delete forever");
    click(&mut ws, "Delete");
    request(&mut ws, json!({"purge":"Old"}));
}

#[test]
fn new_edit_preview_and_writing_modes_keep_the_latest_draft() {
    let (_user, mut ws) = opened();
    publish(&mut ws, &json!({"documents":[]}));
    click(&mut ws, "New document");
    request(&mut ws, json!({"new":true}));
    let mut docs = library();
    publish(&mut ws, &docs);
    let text = "# Tomorrow\n\nBy train.";
    act(&mut ws, "Start writing…", ViewAct::Fill(text.into()));
    request(
        &mut ws,
        json!({"save":{"id":"Draft","opened":"day-1","text":text}}),
    );
    // A late snapshot for this opening cannot echo an old edit into the field.
    publish(&mut ws, &docs);
    assert!(
        tree(&ws)
            .nodes
            .iter()
            .any(|node| node.value.as_deref() == Some(text))
    );
    click(&mut ws, "Focus mode");
    assert!(tree(&ws).lines().contains("Sentence focus"));
    click(&mut ws, "Focus mode");
    assert!(tree(&ws).lines().contains("Paragraph focus"));
    act(&mut ws, "Start writing…", ViewAct::Press("escape".into()));
    assert!(!tree(&ws).lines().contains("Paragraph focus"));
    click(&mut ws, "Typewriter mode");
    click(&mut ws, "Switch font");
    click(&mut ws, "Toggle library");
    assert!(!tree(&ws).lines().contains("Search documents"));
    click(&mut ws, "Preview");
    assert!(!tree(&ws).lines().contains("Start writing"));
    click(&mut ws, "Write");
    let field = prose(ws.slot(SHOWN).unwrap().view().unwrap()).unwrap();
    assert!(field.typewriter && !field.mono);
    assert_eq!(field.value.as_deref(), Some(text));
    tell(
        &mut ws,
        "provider:library",
        SHOWN,
        json!({"library_error":"Could not save"}),
    );
    assert!(tree(&ws).lines().contains("Could not save"));
    docs["current"]["opened"] = json!("day-2");
    publish(&mut ws, &docs);
    tell(
        &mut ws,
        SHOWN,
        SHOWN,
        json!({"typed":"Draft","opened":"day-1","value":"late"}),
    );
    assert!(sent(&mut ws, "library").is_empty());
    assert!(!tree(&ws).lines().contains("Could not save"));
    assert!(
        tree(&ws)
            .nodes
            .iter()
            .any(|node| node.value.as_deref() == Some("# Rail maps"))
    );
}

fn prose(node: &Node) -> Option<&Input> {
    match node {
        Node::Stack(stack) => stack.children.iter().find_map(prose),
        Node::Input(field) if field.prose => Some(field),
        _ => None,
    }
}

#[test]
fn other_windows_cannot_drive_the_guarded_activity() {
    let (_user, mut ws) = opened();
    publish(&mut ws, &library());
    assert!(ws.agent_view(SHOWN).is_err());
    act(
        &mut ws,
        "Search documents",
        ViewAct::Fill("secret query".into()),
    );
    let saved = format!("{:?}", ws.slot(SHOWN).unwrap().state().unwrap().unwrap());
    for private in ["Rail maps", "Hiking", "/private/documents", "secret query"] {
        assert!(!saved.contains(private), "{saved}");
    }
    for message in [
        json!("new"),
        json!({"trash":"Draft"}),
        json!({"typed":"Draft","opened":"day-1","value":"overwrite"}),
    ] {
        ws.send("window-1#shown", SHOWN, data(message));
    }
    assert!(sent(&mut ws, "library").is_empty());
}

#[test]
fn narrow_layout_can_get_back_to_the_library_from_an_oversized_file() {
    let (_user, mut ws) = opened();
    let mut docs = library();
    publish(&mut ws, &docs);
    tell(&mut ws, SHOWN, SHOWN, json!({"measured":true,"width":420}));
    click(&mut ws, "Hiking");
    request(&mut ws, json!({"open":"Trip","trashed":false}));
    docs["current"] = json!({"id":"Trip","opened":"day-2","too_large":true});
    publish(&mut ws, &docs);
    assert!(tree(&ws).lines().contains("Too large"));
    click(&mut ws, "Toggle library");
    assert!(tree(&ws).lines().contains("Search documents"));
}

#[test]
#[ignore = "manual timing of full-library search and prose editing"]
fn documents_view_cost() {
    let (_user, mut ws) = opened();
    let mut docs = library();
    for n in 3..500 {
        docs["documents"].as_array_mut().unwrap().push(row(
            &format!("Draft {n}"),
            &format!("Hiking {n}"),
            false,
            false,
        ));
    }
    publish(&mut ws, &docs);
    for len in [ListWindow::FIRST.len, 12] {
        ws.set_list_window(SHOWN, "documents-all", ListWindow { start: 0, len });
        for mode in ["query", "edit"] {
            let mut samples = Vec::new();
            for i in 0..50 {
                let message = if mode == "query" {
                    json!({"msg":"query","value":if i%2==0 {"hiking 3"} else {""}})
                } else {
                    json!({"typed":"Draft","opened":"day-1","value":format!("{} {i}", "A sentence. ".repeat(150))})
                };
                let msg = data(message);
                let start = std::time::Instant::now();
                ws.send(SHOWN, SHOWN, msg);
                samples.push(start.elapsed());
                ws.take_outbox();
            }
            assert!(ws.problems().is_empty(), "{:?}", ws.problems());
            samples.sort();
            println!(
                "{len} rows {mode} median {:?}, p95 {:?}",
                samples[samples.len() / 2],
                samples[47]
            );
        }
    }
}
