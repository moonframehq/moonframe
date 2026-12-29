//! What plugins add to Simple's header (`header-plugins`), and Memories, the
//! plugin that comes with Simple turned on.
use {
    super::{
        simple_plugins::{simple, sized},
        *,
    },
    crate::{AppLayer, Request, Roots, SHELL},
};

const HEADER: &str = "shell/header-plugins#plugins";
const MEMORIES: &str = "memories";

fn fine(ws: &Workspace) {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn header(ws: &Workspace) -> String {
    fine(ws);
    format!("{:?}", ws.slot(HEADER).unwrap().view().unwrap())
}

fn state(ws: &Workspace, slot: &str, key: &str) -> Option<Data> {
    let state = ws.slot(slot).unwrap().state().unwrap().unwrap();
    state.get(key).cloned()
}

fn press(ws: &mut Workspace, key: &'static str, value: &str) {
    ws.send(HEADER, HEADER, Data::map([(key, value.into())]));
    fine(ws);
}

fn pin(ws: &mut Workspace, name: &str, on: bool) {
    let msg = Data::map([("pin", name.into()), ("on", on.into())]);
    ws.send(HEADER, HEADER, msg);
    fine(ws);
}

/// Simple with the Memories plugin, as it opens.
fn with_memories() -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let app = AppLayer {
        path: root.join("apps/simple"),
        keep: Vec::new(),
    };
    let packages = [
        root.join("examples/projects"),
        root.join("examples/plugins/agents"),
        root.join("examples/plugins/memories"),
        root.join("examples/plugins/schedules"),
    ];
    let folder = user.path().join("user");
    let roots = Roots::profile(root.join("app"), packages, Some(app), None, folder)
        .trusting(&root.join("examples/plugins/memories"));
    let mut ws = Workspace::open(roots, false);
    sized(&mut ws, 680, 480);
    ws.take_outbox();
    (user, ws)
}

fn memory(id: &str, waiting: bool) -> Data {
    Data::map([
        ("id", id.into()),
        ("text", format!("Fact {id}.").as_str().into()),
        ("every", false.into()),
        ("pinned", false.into()),
        ("waiting", waiting.into()),
        ("agent", "claude".into()),
        ("window", "window-3".into()),
    ])
}

fn publish(ws: &mut Workspace, list: Vec<Data>) {
    let count = i64::try_from(list.len()).unwrap();
    let data = Data::map([
        ("available", true.into()),
        ("tools", true.into()),
        ("count", count.into()),
        ("list", Data::List(list)),
    ]);
    ws.set_host("memories", data);
    fine(ws);
}

#[test]
fn the_header_has_a_plugins_button_only_with_one() {
    let (_dir, ws) = simple(&["status"]);
    assert!(!header(&ws).contains("Plugins"));
    let (_dir, ws) = simple(&["header"]);
    assert!(header(&ws).contains("Plugins"));
}

#[test]
fn a_plugin_gets_an_icon_once_pinned_and_keeps_it() {
    let (_dir, mut ws) = simple(&["header"]);
    let tooltip = "in-header";
    assert!(!header(&ws).contains(tooltip), "in the menu until pinned");
    ws.send(HEADER, HEADER, "menu".into());
    let view = header(&ws);
    assert!(view.contains("Keep in-header in the header"), "{view}");
    assert!(view.contains("Manage Plugins"));
    pin(&mut ws, "in-header", true);
    ws.send(HEADER, HEADER, "close".into());
    assert!(header(&ws).contains(tooltip));
    pin(&mut ws, "in-header", false);
    assert!(!header(&ws).contains(tooltip));
}

#[test]
fn the_menu_opens_a_plugin_that_is_not_pinned() {
    let (_dir, mut ws) = simple(&["header"]);
    ws.send(HEADER, HEADER, "menu".into());
    let asked = ws.take_requests();
    let grows = |(_, request): &(_, Request)| matches!(request, Request::Grow(_));
    assert!(asked.iter().any(grows), "a launcher has no room for it");
    press(&mut ws, "open", "in-header");
    assert_eq!(state(&ws, HEADER, "menu"), Some(false.into()));
    let view = ws.slot(HEADER).unwrap().view().unwrap();
    assert!(format!("{view:?}").contains("Mount"), "{view:?}");
    assert_eq!(state(&ws, SHELL, "tools"), Some(true.into()));
    ws.send(HEADER, HEADER, "close".into());
    assert_eq!(state(&ws, HEADER, "open"), None);
    assert_eq!(state(&ws, SHELL, "tools"), Some(false.into()));
}

#[test]
fn what_a_plugin_says_of_itself_is_shown_short_or_not_at_all() {
    let (_dir, mut ws) = simple(&["header"]);
    let say = |ws: &mut Workspace, value: Data| {
        ws.send(SHELL, "topic:simple/header/in-header", value);
        ws.send(HEADER, HEADER, "close".into());
        ws.send(HEADER, HEADER, "menu".into());
        header(ws)
    };
    let long = "é".repeat(500);
    let view = say(&mut ws, Data::map([("text", long.as_str().into())]));
    assert!(view.contains(&"é".repeat(24)) && !view.contains(&"é".repeat(25)));
    for odd in [
        Data::from(3.0),
        "no".into(),
        Data::map([("text", 3.0.into())]),
    ] {
        assert!(say(&mut ws, odd).contains("in-header"));
    }
}

#[test]
fn memories_waits_for_the_first_and_marks_what_agents_saved() {
    let (_dir, mut ws) = with_memories();
    assert!(!header(&ws).contains("brain"), "nothing to open yet");
    publish(&mut ws, Vec::new());
    assert!(!header(&ws).contains("brain"));
    publish(&mut ws, vec![memory("1", true)]);
    let view = header(&ws);
    assert!(view.contains("Memories, 1 to review"), "{view}");

    press(&mut ws, "open", MEMORIES);
    assert_eq!(state(&ws, MEMORIES, "open"), Some(true.into()));
    assert_eq!(state(&ws, MEMORIES, "seen"), Some(Data::Integer(1)));
    let told = |ws: &Workspace, key: &str| {
        let status = state(ws, HEADER, "status").unwrap();
        status.get(MEMORIES).unwrap().get(key).cloned()
    };
    assert_eq!(told(&ws, "dot"), Some(false.into()), "seen now");
    ws.send(HEADER, HEADER, "close".into());
    publish(&mut ws, vec![memory("2", false), memory("1", false)]);
    assert_eq!(told(&ws, "dot"), Some(true.into()));
    assert_eq!(told(&ws, "text"), Some("1 new".into()));
}

#[test]
fn what_was_there_before_the_plugin_is_no_news() {
    let (_dir, mut ws) = with_memories();
    publish(&mut ws, vec![memory("7", false)]);
    assert!(header(&ws).contains("brain"));
    assert!(!header(&ws).contains("1 new"));
}

#[test]
fn the_memories_panel_asks_the_provider_and_escape_closes_it() {
    let (_dir, mut ws) = with_memories();
    publish(&mut ws, vec![memory("1", false)]);
    ws.take_outbox();
    press(&mut ws, "open", MEMORIES);
    let panel = "memories/memories#panel";
    let view = format!("{:?}", ws.slot(panel).unwrap().view().unwrap());
    assert!(view.contains("Fact 1."), "{view}");
    let out = ws.take_outbox();
    let look = out.iter().find(|(to, ..)| to == "memories");
    let (_, from, msg) = look.expect("it looks for what other apps changed");
    assert_eq!(from.split(['/', '#']).next(), Some(MEMORIES), "{from}");
    assert_eq!(msg.get("look"), Some(&true.into()));

    ws.send(panel, panel, "clear".into());
    fine(&ws);
    assert_eq!(state(&ws, HEADER, "open"), None);
    assert_eq!(state(&ws, MEMORIES, "open"), Some(false.into()));
    // And opens again: what closed it is not heard twice.
    press(&mut ws, "open", MEMORIES);
    assert_eq!(state(&ws, HEADER, "open"), Some(MEMORIES.into()));
}

#[test]
fn the_memories_panel_offers_to_learn_from_past_chats() {
    const YEAR: &str = "shell/learn-year#learn";
    let (_dir, mut ws) = with_memories();
    publish(&mut ws, vec![memory("1", false)]);
    press(&mut ws, "open", MEMORIES);
    let panel = "memories/memories#panel";
    let offers =
        |ws: &Workspace| format!("{:?}", ws.slot(panel).unwrap().view().unwrap()).contains("Learn");
    assert!(!offers(&ws), "no agent has chats");
    let apps = Data::List(vec![Data::map([("id", "claude".into())])]);
    ws.set_host("past", Data::map([("apps", apps)]));
    assert!(offers(&ws));

    ws.take_requests();
    ws.send(panel, panel, "learn".into());
    fine(&ws);
    assert_eq!(state(&ws, HEADER, "open"), None, "the dialog takes over");
    assert_eq!(state(&ws, YEAR, "open"), Some(true.into()));
    let asked = ws.take_requests();
    let mut grows = asked
        .iter()
        .filter(|(_, request)| matches!(request, Request::Grow(_)));
    let (from, _) = grows.next_back().unwrap();
    assert_eq!(from, YEAR, "the panel's room is given back first");

    // Neither the next launch nor closing the panel again opens it.
    ws.send(YEAR, YEAR, "close".into());
    ws.reload();
    press(&mut ws, "open", MEMORIES);
    ws.send(HEADER, HEADER, "close".into());
    fine(&ws);
    assert_eq!(state(&ws, YEAR, "open"), Some(false.into()));
}

/// They wait in the bar for `learn-myself` and draw nothing there: in its flow,
/// each would leave a gap between two buttons.
#[test]
fn the_learn_dialogs_take_no_room_in_the_header() {
    let (_dir, mut ws) = with_memories();
    for (slot, opens) in [
        ("shell/learn-chats#learn", "open"),
        ("shell/learn-year#learn", "learn"),
    ] {
        for msg in ["close", opens] {
            ws.send(SHELL, slot, msg.into());
            fine(&ws);
            assert_eq!(state(&ws, slot, "open"), Some((msg == opens).into()));
            let view = ws.slot(slot).unwrap().view().unwrap();
            let Node::Stack(row) = view else {
                panic!("{slot}: {view:?}");
            };
            assert!(row.frame.float.is_some(), "{slot} after {msg}");
        }
    }
}

#[test]
fn what_the_header_has_an_icon_for_keeps_its_key_out_of_the_menus() {
    let (_dir, ws) = with_memories();
    let items = ws.menus().iter().flat_map(|menu| &menu.items);
    let items: Vec<_> = items
        .filter_map(|entry| match entry {
            crate::MenuEntry::Item(item) => Some((item, entry.listed())),
            crate::MenuEntry::Separator => None,
        })
        .collect();
    for label in ["Earlier Chats", "Saved UIs"] {
        let (item, listed) = items.iter().find(|(item, _)| item.label == label).unwrap();
        assert!(item.shortcut.is_some() && !listed, "{label}");
    }
    assert!(!items.iter().any(|(item, _)| item.label == "Home"));
    for label in ["Agents", "Schedules"] {
        assert!(
            items.iter().any(|(item, on)| item.label == label && *on),
            "{label}"
        );
    }
}

#[test]
fn no_other_mod_drives_the_memories() {
    let (_dir, mut ws) = with_memories();
    publish(&mut ws, vec![memory("1", false)]);
    press(&mut ws, "open", MEMORIES);
    ws.take_outbox();
    let forget = Data::map([("forget", "1".into())]);
    ws.send(SHELL, MEMORIES, forget.clone());
    ws.send(SHELL, "memories/memories#panel", forget);
    let out = ws.take_outbox();
    assert!(!out.iter().any(|(to, ..)| to == "memories"), "{out:?}");
}

#[test]
fn a_panel_open_as_the_app_quit_is_not_open_in_the_next_run() {
    let (_dir, mut ws) = with_memories();
    // What the last run left in the topic, before the header is drawn anew.
    ws.send(SHELL, "topic:simple/header-open", MEMORIES.into());
    assert_eq!(state(&ws, MEMORIES, "open"), Some(true.into()));
    ws.reload();
    fine(&ws);
    assert_eq!(state(&ws, MEMORIES, "open"), Some(false.into()));
    publish(&mut ws, vec![memory("1", false)]);
    publish(&mut ws, vec![memory("2", false), memory("1", false)]);
    assert!(header(&ws).contains("Memories, 1 new"));
}
