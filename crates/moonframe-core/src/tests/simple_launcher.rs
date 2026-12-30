//! Exercise real Simple controls without a desktop, global shortcut or provider.
use {
    super::{
        plugin_packages::{Opened, data, host, sent, tell, words},
        *,
    },
    crate::{AppLayer, Hotkey, Input, Request, Roots},
    serde_json::{Value, json},
    std::time::Instant,
};

const NAME: &str = "launcher_apps";
const SHOWN: &str = "launcher#shown";

fn opened(hotkey: bool) -> Opened {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let plugin = root.join("examples/plugins/launcher");
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects"), plugin.clone()],
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: vec![],
        }),
        None,
        user.path().join("user"),
    );
    let mut ws = Workspace::open_with_capabilities(
        roots,
        false,
        None,
        [("hotkey".to_owned(), hotkey)].into(),
    );
    assert!(ws.plugin_turned_on(&plugin));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(sent(&mut ws, NAME).is_empty());
    assert!(
        ws.take_requests()
            .iter()
            .all(|(_, r)| !matches!(r, Request::Hotkey(_)))
    );
    assert!(field(&ws).focus);
    (user, ws)
}

fn field(ws: &Workspace) -> &Input {
    fn find(node: &Node) -> Option<&Input> {
        match node {
            Node::Input(input) => Some(input),
            Node::Stack(stack) => stack.children.iter().find_map(find),
            _ => None,
        }
    }
    find(ws.slot(SHOWN).unwrap().view().unwrap()).unwrap()
}

fn key(ws: &Workspace, name: &str) -> Data {
    let input = field(ws);
    let msg = match name {
        "enter" => input.submit.as_ref().unwrap(),
        _ => {
            &input
                .keys
                .iter()
                .find(|(chord, _)| chord.key == name)
                .unwrap()
                .1
        },
    };
    Input::message(msg, input.value.as_deref().unwrap_or_default())
}

fn button(ws: &Workspace, label: &str) -> Action {
    fn find(node: &Node, label: &str) -> Option<Action> {
        match node {
            Node::Button(b) if !b.disabled && b.label == label => b.action.clone(),
            Node::Stack(s) => s.children.iter().find_map(|child| find(child, label)),
            _ => None,
        }
    }
    find(ws.slot(SHOWN).unwrap().view().unwrap(), label)
        .unwrap_or_else(|| panic!("missing {label}: {}", words(ws, SHOWN)))
}

fn asked(ws: &mut Workspace, action: &str) -> Data {
    let outbox: Vec<_> = ws
        .take_outbox()
        .into_iter()
        .filter(|(to, ..)| to == NAME)
        .collect();
    let [(_, from, msg)] = outbox.as_slice() else {
        panic!("{outbox:?}")
    };
    assert_eq!(from, SHOWN);
    assert_eq!(msg.get("action"), Some(&action.into()));
    assert!(
        matches!(msg.get("request"), Some(Data::Integer(_))),
        "{msg:?}"
    );
    msg.clone()
}

fn reply(ws: &mut Workspace, request: &Data, mut response: Value) {
    let Data::Integer(id) = request.get("request").unwrap() else {
        panic!()
    };
    response["request"] = json!(id);
    tell(ws, "provider:launcher_apps", SHOWN, response);
}

fn search(ws: &mut Workspace, text: &str) -> Data {
    let edit = Input::message(field(ws).change.as_ref().unwrap(), text);
    ws.send(SHOWN, SHOWN, edit);
    let msg = asked(ws, "search");
    assert_eq!(msg.get("text"), Some(&text.into()));
    msg
}

fn results(ws: &mut Workspace, request: &Data) {
    reply(
        ws,
        request,
        json!({
            "total":2, "offset":0, "has_recent":true, "rows":[
                {"name":"Code", "token":"code-id", "pinned":true, "recent":true},
                {"name":"Xcode", "token":"xcode-id", "pinned":false, "recent":false}
            ]
        }),
    );
    assert!(words(ws, SHOWN).contains("Xcode"));
}

#[test]
fn return_launches_only_the_selected_result_and_only_once() {
    let (_user, mut ws) = opened(false);
    let search = search(&mut ws, "code");
    let early = key(&ws, "enter");
    ws.send(SHOWN, SHOWN, early.clone());
    results(&mut ws, &search);
    ws.send(SHOWN, SHOWN, early);
    assert!(sent(&mut ws, NAME).is_empty());
    ws.send(SHOWN, SHOWN, key(&ws, "down"));
    let enter = key(&ws, "enter");
    ws.send(SHOWN, SHOWN, enter.clone());
    let launch = asked(&mut ws, "launch");
    assert_eq!(launch.get("token"), Some(&"xcode-id".into()));
    ws.send(SHOWN, SHOWN, enter.clone());
    assert!(sent(&mut ws, NAME).is_empty());
    reply(&mut ws, &launch, json!({"opened":"Xcode"}));
    let recents = asked(&mut ws, "search");
    assert_eq!(recents.get("text"), Some(&"".into()));
    results(&mut ws, &recents);
    ws.send(SHOWN, SHOWN, enter);
    assert!(sent(&mut ws, NAME).is_empty());
    ws.send(SHOWN, SHOWN, key(&ws, "1"));
    let first = asked(&mut ws, "launch");
    assert_eq!(first.get("token"), Some(&"code-id".into()));
    reply(&mut ws, &first, json!({"problem":"Desktop refused"}));
    assert!(words(&ws, SHOWN).contains("Desktop refused"));
}

#[test]
fn buttons_maintain_shortcuts_and_clear_only_on_request() {
    let (_user, mut ws) = opened(false);
    ws.dispatch(SHOWN, &button(&ws, "Browse installed apps"));
    let browse = asked(&mut ws, "search");
    results(&mut ws, &browse);
    ws.dispatch(SHOWN, &button(&ws, "Pin"));
    let pin = asked(&mut ws, "pin");
    assert_eq!(pin.get("token"), Some(&"xcode-id".into()));
    reply(&mut ws, &pin, json!({"changed":true}));
    let browse = asked(&mut ws, "search");
    results(&mut ws, &browse);
    ws.dispatch(SHOWN, &button(&ws, "Clear recents"));
    asked(&mut ws, "clear");
}

#[test]
fn guarded_activity_ignores_foreign_controls_and_unrelated_publications() {
    let (_user, mut ws) = opened(false);
    let query = search(&mut ws, "private query");
    results(&mut ws, &query);
    let before = ws.slot(SHOWN).unwrap().content_revision().unwrap();
    host(&mut ws, NAME, json!({"rows":[{"name":"Wrong window"}]}));
    assert_eq!(ws.slot(SHOWN).unwrap().content_revision().unwrap(), before);
    assert!(!words(&ws, SHOWN).contains("Wrong window"));
    let state = format!("{:?}", ws.slot(SHOWN).unwrap().state());
    for secret in ["private query", "Xcode", "code-id"] {
        assert!(!state.contains(secret));
    }
    let enter = key(&ws, "enter");
    ws.send("another-mod", SHOWN, enter.clone());
    ws.send(
        "provider:other",
        SHOWN,
        data(json!({"open":true,"token":"code-id"})),
    );
    assert!(sent(&mut ws, NAME).is_empty());
    tell(&mut ws, SHELL, SHELL, json!({"activity":false}));
    tell(&mut ws, SHELL, SHELL, json!({"activity":"launcher"}));
    ws.send(SHOWN, SHOWN, enter);
    assert!(!words(&ws, SHOWN).contains("Xcode"));
    assert!(sent(&mut ws, NAME).is_empty());
}

#[test]
fn shortcut_is_opt_in_and_only_activates_simple() {
    let (_user, mut ws) = opened(true);
    let enable = button(&ws, "Enable global shortcut");
    ws.send("another-mod", SHOWN, data(json!({"toggle":true})));
    assert!(ws.take_requests().is_empty());
    ws.dispatch(SHOWN, &enable);
    let requests = ws.take_requests();
    let [
        (
            owner,
            Request::Hotkey(Hotkey::Claim {
                keys,
                msg,
                to: None,
                ..
            }),
        ),
    ] = requests.as_slice()
    else {
        panic!("{requests:?}")
    };
    assert_eq!(owner, SHOWN);
    assert_eq!(keys, "ctrl-shift-space");
    host(&mut ws, "hotkeys", json!({"ctrl-shift-space":"taken"}));
    assert!(words(&ws, SHOWN).contains("In use"));
    host(&mut ws, "hotkeys", json!({"ctrl-shift-space":"claimed"}));
    ws.send("app:hotkey", SHOWN, msg.clone());
    assert_eq!(ws.take_requests(), [(
        SHOWN.to_owned(),
        Request::Command(Command::Activate)
    )]);
    assert!(sent(&mut ws, NAME).is_empty());
    ws.dispatch(SHOWN, &button(&ws, "Disable global shortcut"));
    assert!(matches!(ws.take_requests().as_slice(), [(
        _,
        Request::Hotkey(Hotkey::Release { .. })
    )]));
    ws.send("app:hotkey", SHOWN, msg.clone());
    assert!(ws.take_requests().is_empty());
    let (_user, ws) = opened(false);
    assert!(!words(&ws, SHOWN).contains("global shortcut"));
}

#[test]
#[ignore = "manual release benchmark for typing and rendering one page in Simple"]
fn launcher_input_cost() {
    let (_user, mut ws) = opened(false);
    let rows: Vec<_> = (0..8)
        .map(|i| json!({"name":format!("Desktop tool {i}"),"token":format!("handle-{i}")}))
        .collect();
    let mut elapsed = Vec::new();
    for i in 0..100 {
        let text = format!("test {i}");
        let snapshot = json!({"total":2000,"offset":0,"rows":rows});
        let start = Instant::now();
        let query = search(&mut ws, &text);
        reply(&mut ws, &query, snapshot);
        elapsed.push(start.elapsed());
    }
    elapsed.sort();
    println!(
        "type and render eight results: median {:?}, p95 {:?}",
        elapsed[50], elapsed[95]
    );
}
