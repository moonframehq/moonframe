//! The real Simple activity, its hosted timeline, and its private protocol.
//! moonframe-edits exercises the other end with actual window dispatches.
use {
    super::{
        plugin_packages::{Opened, data, host, simple, tell, words},
        *,
    },
    crate::{ListWindow, PickKind, Request},
    serde_json::{Value, json},
};

const SHOWN: &str = "video-studio#shown";
const EDIT: &str = "provider:edit";

fn snapshot(count: usize) -> Value {
    let mut media = json!({});
    let mut clips = vec![];
    for i in 0..count {
        let id = format!("m{i}");
        media[&id] = json!({"name":format!("Take {i:04}"),"path":format!("/private/{id}.mov"),
            "video":true,"audio":false,"duration":6.7});
        clips.push(json!({"id":format!("c{i}"),"start":3*i,"duration":3,"media":id}));
    }
    let doc = json!({"name":"Private cut","width":1920,"height":1080,"fps":25,"media":media,
        "tracks":[{"id":"V1","name":"Camera","kind":"video","clips":clips},
            {"id":"T1","name":"Titles","kind":"title","clips":[{"id":"title","start":3,"duration":2,"text":"Daybreak"}]}]});
    json!({"project":{"revision":4,"document":doc,"document_json":[doc.to_string()],
        "playhead":0,"duration":3*count,"selected":[],"can_undo":true,"can_redo":true}})
}

#[track_caller]
fn requests(ws: &mut Workspace, expected: Vec<Value>) {
    let actual: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == "edit" || to == "media")
        .collect();
    let expected: Vec<_> = expected
        .into_iter()
        .map(|msg| ("edit".to_owned(), SHOWN.to_owned(), data(msg)))
        .collect();
    assert_eq!(actual, expected);
}

fn opened(count: usize) -> Opened {
    let (dir, mut ws) = simple("video-studio");
    host(
        &mut ws,
        "edit",
        json!({"document":{"name":"Wrong project"}}),
    );
    requests(&mut ws, vec![]);
    tell(&mut ws, SHELL, SHELL, json!({"activity":"video-studio"}));
    requests(&mut ws, vec![json!({"watch":true})]);
    assert!(!words(&ws, SHOWN).contains("Wrong project"));
    tell(&mut ws, EDIT, SHOWN, snapshot(count));
    assert!(words(&ws, SHOWN).contains("Private cut"));
    (dir, ws)
}

fn find<T>(node: &Node, read: &impl Fn(&Node) -> Option<T>) -> Option<T> {
    read(node).or_else(|| match node {
        Node::Stack(stack) => stack.children.iter().find_map(|n| find(n, read)),
        Node::List(list) => list.rows.iter().find_map(|n| find(n, read)),
        Node::Popover(p) if p.open => find(&p.content, read),
        Node::Popover(p) => p.anchor.iter().find_map(|n| find(n, read)),
        _ => None,
    })
}

fn view(ws: &Workspace) -> &Node {
    ws.slot(SHOWN).unwrap().view().unwrap()
}

fn timeline(ws: &Workspace) -> Data {
    find(view(ws), &|n| match n {
        Node::View(v) if v.name == "tracks" => Some(v.props.clone()),
        _ => None,
    })
    .unwrap()
}

#[track_caller]
fn click(ws: &mut Workspace, message: Value) {
    let expected = data(message);
    let action = find(view(ws), &|n| {
        let a = match n {
            Node::Stack(s) => s.action.as_ref()?,
            Node::Button(b) if !b.disabled => b.action.as_ref()?,
            _ => return None,
        };
        matches!(a, Action::Send{msg,..} if *msg==expected).then(|| a.clone())
    })
    .unwrap_or_else(|| panic!("No {expected:?} in {}", words(ws, SHOWN)));
    ws.dispatch(SHOWN, &action);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn edit_gestures_monitor_and_selection_controls_use_the_native_timeline() {
    let (_dir, mut ws) = opened(2);
    assert_eq!(timeline(&ws).get("snap"), Some(&true.into()));
    click(&mut ws, json!("snap"));
    click(&mut ws, json!("fit"));
    assert_eq!(timeline(&ws).get("snap"), Some(&false.into()));
    assert_eq!(
        timeline(&ws).get("camera").unwrap().get("fit"),
        Some(&true.into())
    );
    tell(&mut ws, SHOWN, SHOWN, json!({"selected":["c0"]}));
    tell(&mut ws, SHOWN, SHOWN, json!({"seek":1.25}));
    requests(&mut ws, vec![
        json!({"select":["c0"]}),
        json!({"seek":1.25}),
    ]);
    tell(
        &mut ws,
        EDIT,
        SHOWN,
        json!({"selection":{"selected":["c0"]}}),
    );
    tell(&mut ws, EDIT, SHOWN, json!({"playhead":1.24}));
    assert_eq!(timeline(&ws).get("selected"), Some(&data(json!(["c0"]))));
    click(&mut ws, json!({"trim":"end"}));
    click(&mut ws, json!({"swap":1}));
    requests(&mut ws, vec![
        json!({"label":"Trim to playhead","apply":{"op":"trim","clip":"c0","edge":"end","to":1.24}}),
        json!({"label":"Swap shots","apply":[{"op":"move","clip":"c0","start":7},
        {"op":"move","clip":"c1","start":0},{"op":"move","clip":"c0","start":3}]}),
    ]);
    let ops = json!([{"op":"move","clip":"c1","start":8}]);
    tell(
        &mut ws,
        SHOWN,
        SHOWN,
        json!({"edit":{"ops":ops,"label":"Move"}}),
    );
    click(&mut ws, json!("split"));
    click(&mut ws, json!("ripple"));
    click(&mut ws, json!("undo"));
    click(&mut ws, json!("redo"));
    requests(&mut ws, vec![
        json!({"apply":ops,"label":"Move"}),
        json!({"split_playhead":true}),
        json!({"delete_selected":true,"ripple":true}),
        json!({"undo":true}),
        json!({"redo":true}),
    ]);
    tell(&mut ws, EDIT, SHOWN, json!({"playhead":3.5}));
    assert!(words(&ws, SHOWN).contains("Daybreak"));
    assert!(words(&ws, SHOWN).contains("Take 0001"));
    tell(&mut ws, SHOWN, SHOWN, json!({"measured":true,"width":420}));
    assert!(!words(&ws, SHOWN).contains("Monitor"));
    click(&mut ws, json!("toggle"));
    assert!(words(&ws, SHOWN).contains("Daybreak"));
    tell(&mut ws, EDIT, SHOWN, json!({"problem":"V1 is locked"}));
    assert!(words(&ws, SHOWN).contains("V1 is locked"));
}

#[test]
fn open_save_and_import_need_their_own_live_chooser_answer() {
    for (kind, path) in [
        ("open", "/private/cut.json"),
        ("save", "/private/save.json"),
        ("import", "/private/new.mov"),
    ] {
        let (_dir, mut ws) = opened(2);
        ws.take_requests();
        click(&mut ws, json!(kind));
        requests(&mut ws, vec![json!({"panel":kind})]);
        tell(
            &mut ws,
            EDIT,
            SHOWN,
            json!({"panel":kind,"token":"only-here"}),
        );
        let pick = ws
            .take_requests()
            .into_iter()
            .find_map(|(owner, r)| match r {
                Request::Pick(pick) if owner == SHOWN => Some(pick),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            pick.kind,
            if kind == "save" {
                PickKind::Save
            } else {
                PickKind::Open
            }
        );
        assert_eq!(pick.multiple, kind == "import");
        tell(
            &mut ws,
            SHOWN,
            SHOWN,
            json!({"picked":kind,"token":"wrong","paths":[path],"path":path}),
        );
        requests(&mut ws, vec![]);
        let answer = pick.answer(Some(vec![path.into()]));
        ws.send("app:pick", SHOWN, answer.clone());
        let picked = if kind == "import" {
            json!([path])
        } else {
            json!(path)
        };
        requests(&mut ws, vec![json!({(kind):picked,"token":"only-here"})]);
        ws.send("app:pick", SHOWN, answer);
        requests(&mut ws, vec![]);
    }
}

#[test]
fn saved_state_agents_and_neighboring_windows_have_no_project_access() {
    let (_dir, mut ws) = opened(2);
    assert!(ws.agent_view(SHOWN).is_err());
    tell(
        &mut ws,
        SHOWN,
        SHOWN,
        json!({"msg":"query","value":"sensitive words"}),
    );
    click(&mut ws, json!("save"));
    requests(&mut ws, vec![json!({"panel":"save"})]);
    tell(
        &mut ws,
        EDIT,
        SHOWN,
        json!({"panel":"save","token":"secret"}),
    );
    let state = format!("{:?}", ws.slot(SHOWN).unwrap().state().unwrap());
    for private in [
        "Private cut",
        "Take 0000",
        "sensitive words",
        "/private",
        "secret",
    ] {
        assert!(!state.contains(private), "{state}");
    }
    assert!(!words(&ws, "video-studio").contains("Private cut"));
    for msg in [
        json!({"picked":"save","token":"secret","path":"/bad.json"}),
        json!({"project":{"filename":"stolen"}}),
        json!("undo"),
    ] {
        ws.send("window-1#shown", SHOWN, data(msg));
    }
    requests(&mut ws, vec![]);
    assert!(words(&ws, SHOWN).contains("Private cut"));
}

#[test]
fn a_large_bin_builds_only_visible_rows_and_search_does_not_call_the_provider() {
    let (_dir, mut ws) = opened(500);
    let range = ListWindow {
        start: 210,
        len: 10,
    };
    ws.set_list_window(SHOWN, "studio-bin", range);
    let visible = find(view(&ws), &|n| match n {
        Node::List(list) => Some((list.start, list.rows.len())),
        _ => None,
    });
    assert_eq!(visible, Some((range.start, range.len)));
    ws.set_list_window(SHOWN, "studio-bin", ListWindow { start: 0, len: 10 });
    tell(
        &mut ws,
        SHOWN,
        SHOWN,
        json!({"msg":"query","value":"TAKE 0432"}),
    );
    requests(&mut ws, vec![]);
    click(&mut ws, json!({"append":"m432"}));
    requests(&mut ws, vec![json!({"label":"Append Take 0432","apply":[
        {"op":"insert","track":"V1","clip":{"media":"m432","id":"","start":1500,"duration":6.68,"in":0}}
    ]})]);
}

#[test]
#[ignore = "manual timing of playhead updates and bin search"]
fn studio_cost() {
    let (_dir, mut ws) = opened(500);
    ws.set_list_window(SHOWN, "studio-bin", ListWindow { start: 0, len: 10 });
    for mode in ["scrub", "search"] {
        let mut samples = vec![];
        for i in 0..60 {
            let (from, msg) = if mode == "scrub" {
                (EDIT, json!({"playhead":i*7}))
            } else {
                (
                    SHOWN,
                    json!({"msg":"query","value":if i%2==0{"take 02"}else{""}}),
                )
            };
            let message = data(msg);
            let start = std::time::Instant::now();
            ws.send(from, SHOWN, message);
            samples.push(start.elapsed());
        }
        samples.sort();
        eprintln!(
            "{mode} median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        requests(&mut ws, vec![]);
    }
}

#[test]
fn frame_preview_is_inline_and_only_for_the_current_shot() {
    let (_dir, simple) = simple("video-studio");
    let mut ws = Workspace::open_with_capabilities(
        simple.roots().clone(),
        false,
        None,
        [("browser".to_owned(), true), ("tracks".to_owned(), true)].into(),
    );
    ws.set_window(crate::WindowState {
        platform: crate::Platform::Macos,
        ..Default::default()
    });
    tell(&mut ws, SHELL, SHELL, json!({"activity":"video-studio"}));
    requests(&mut ws, vec![json!({"watch":true})]);
    tell(&mut ws, EDIT, SHOWN, snapshot(2));
    let frame = |ws: &Workspace| {
        find(view(ws), &|node| {
            let Node::Document(doc) = node else {
                return None;
            };
            let crate::DocumentSource::Html(html) = &doc.source else {
                panic!("no preview files")
            };
            Some(html.clone())
        })
    };
    click(&mut ws, json!("preview"));
    requests(&mut ws, vec![json!({"preview":true})]);
    tell(
        &mut ws,
        EDIT,
        SHOWN,
        json!({"at":0,"revision":3,"jpeg":"old"}),
    );
    assert!(frame(&ws).is_none());
    click(&mut ws, json!("preview"));
    tell(
        &mut ws,
        EDIT,
        SHOWN,
        json!({"at":0,"revision":4,"jpeg":"/9j/AA=="}),
    );
    let html = frame(&ws).unwrap();
    assert!(html.contains("data:image/jpeg;base64,/9j/AA=="));
    assert!(!html.contains("private"));
    tell(&mut ws, EDIT, SHOWN, json!({"playhead":3}));
    assert!(frame(&ws).is_none());
}
