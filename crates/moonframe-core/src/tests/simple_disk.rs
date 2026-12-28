//! Simple's `disk-window` (`apps/simple`): what it asks the `diskmap`
//! provider as the user goes into their folders, and who sees them.
use super::*;

fn map<const N: usize>(fields: [(&'static str, Data); N]) -> Data {
    Data::map(fields)
}

/// A window an agent wrote, with a map of the home folder, and the map's name.
fn open() -> (tempfile::TempDir, Workspace, String) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"local disk_window = use "disk-window"
        return mod {
            agents = true,
            view = function() return disk_window { id = "disk" } end,
        }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = [
        root.join("app"),
        root.join("examples/projects"),
        root.join("apps/simple"),
        user.path().to_owned(),
    ];
    let mut ws = Workspace::open(crate::Roots::new(roots), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let out = ws.take_outbox();
    let (_, from, msg) = out.iter().find(|(to, ..)| to == "diskmap").unwrap();
    assert_eq!(msg, &map([("look", "~".into()), ("groups", true.into())]));
    (user, ws, from.clone())
}

fn entry(name: &str, size: i64, dir: bool) -> Data {
    map([
        ("name", name.into()),
        ("path", format!("/home/me/{name}").into()),
        ("dir", dir.into()),
        ("allocated", size.into()),
        ("allocated_label", format!("{size} GiB").into()),
        ("files", 3.into()),
        ("category", "media".into()),
        ("category_label", "Media".into()),
        ("left", 0.0.into()),
        ("top", 0.0.into()),
        ("width", 0.5.into()),
        ("height", 1.0.into()),
        ("px_w", 300.0.into()),
        ("px_h", 300.0.into()),
    ])
}

/// What the provider says once the folder is measured.
fn told() -> Data {
    let crumb = |name: &str, path: &str| map([("name", name.into()), ("path", path.into())]);
    let entries = vec![entry("Footage", 412, true), entry("backup.zip", 121, false)];
    let total = map([
        ("allocated", 533.into()),
        ("allocated_label", "533 GiB".into()),
        ("files", 4.into()),
    ]);
    let finding = map([
        ("name", "target".into()),
        ("path", "/home/me/Movies/my code/target".into()),
        ("kind", "build_output".into()),
        ("reason", "build output".into()),
        ("bytes_label", "9 GiB".into()),
    ]);
    let shown = map([
        ("findings", Data::List(vec![finding])),
        ("state", "ready".into()),
        ("root", "/home/me".into()),
        ("root_name", "me".into()),
        ("focus", "/home/me/Movies".into()),
        (
            "breadcrumbs",
            Data::List(vec![
                crumb("me", "/home/me"),
                crumb("Movies", "/home/me/Movies"),
            ]),
        ),
        ("total", total),
        ("nodes", Data::List(entries.clone())),
        (
            "other",
            map([("count", 1204.into()), ("allocated_label", "7 GiB".into())]),
        ),
        ("tiles", Data::List(entries)),
    ]);
    map([("map", shown)])
}

fn hear(ws: &mut Workspace, disk: &str, msg: Data) {
    ws.send("provider:diskmap", disk, msg);
}

/// Sends the map its own message; what it then asks the provider.
fn act(ws: &mut Workspace, disk: &str, msg: Data) -> Vec<Data> {
    ws.send(disk, disk, msg);
    let out = ws.take_outbox().into_iter();
    out.filter(|(to, ..)| to == "diskmap")
        .map(|(_, _, msg)| msg)
        .collect()
}

fn shown(ws: &Workspace, disk: &str) -> String {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    format!("{:?}", ws.slot(disk).unwrap().view().unwrap())
}

#[test]
fn a_box_is_picked_then_gone_into() {
    let (_user, mut ws, disk) = open();
    hear(&mut ws, &disk, told());
    let view = shown(&ws, &disk);
    assert!(view.contains("533 GiB") && view.contains("Home folder"));
    assert!(view.contains("Footage") && !view.contains("Look Inside"));

    let pick = |path: &str| map([("diskmap_pick", path.into())]);
    let footage = "/home/me/Footage";
    assert!(act(&mut ws, &disk, pick(footage)).is_empty());
    assert!(shown(&ws, &disk).contains("Look Inside"));
    let into = [map([("focus", footage.into())])];
    assert_eq!(act(&mut ws, &disk, pick(footage)), into);

    // A file is only picked, and shown where it is.
    let file = "/home/me/backup.zip";
    act(&mut ws, &disk, pick(file));
    assert!(act(&mut ws, &disk, pick(file)).is_empty());
    let reveal = [map([("reveal", file.into())])];
    assert_eq!(act(&mut ws, &disk, "reveal".into()), reveal);

    let out = [map([("focus", "/home/me".into())])];
    assert_eq!(act(&mut ws, &disk, "out".into()), out);
}

#[test]
fn a_list_says_the_same_and_what_could_be_freed_is_a_click_away() {
    let (_user, mut ws, disk) = open();
    hear(&mut ws, &disk, told());
    act(&mut ws, &disk, map([("show", "list".into())]));
    let view = shown(&ws, &disk);
    assert!(view.contains("9 GiB") && view.contains("my code/target"));
    assert!(view.contains("Made again by a build") && view.contains("disk-list"));
    // It says that there is more than it lists.
    assert!(view.contains("1,204 smaller ones") && view.contains("7 GiB"));
    // Measuring again stays in the folder shown.
    let again = act(&mut ws, &disk, "again".into());
    assert_eq!(again[0].get("rescan"), Some(&"/home/me".into()));
    assert_eq!(again[0].get("focus"), Some(&"/home/me/Movies".into()));
    let target = "/home/me/Movies/my code/target";
    let into = [map([("focus", target.into())])];
    assert_eq!(act(&mut ws, &disk, map([("go", target.into())])), into);
    // Up from nothing picked is the last there is.
    act(&mut ws, &disk, "previous".into());
    assert!(shown(&ws, &disk).contains("Show in Folder"));
}

#[test]
fn the_boxes_are_laid_out_for_the_room_there_is_once_it_changes() {
    let (_user, mut ws, disk) = open();
    hear(&mut ws, &disk, told());
    let size = |width: i64| {
        map([
            ("measured", true.into()),
            ("width", width.into()),
            ("height", 500.into()),
        ])
    };
    let asked = act(&mut ws, &disk, size(780));
    let room = asked[0].get("viewport").unwrap();
    assert_eq!(room.get("width"), Some(&780.into()));
    assert!(act(&mut ws, &disk, size(784)).is_empty());
    assert_eq!(act(&mut ws, &disk, size(800)).len(), 1);
}

#[test]
fn neither_the_window_nor_an_agent_sees_what_is_there() {
    let (_user, mut ws, disk) = open();
    hear(&mut ws, &disk, told());
    ws.take_outbox();
    let offered = ws.agent_views();
    assert!(offered.contains("shell") && !offered.contains(&disk));
    assert!(ws.agent_view("disk-map").is_err());
    let tree = ws
        .view_tree("shell", &|name| offered.contains(name), &|_, _| None)
        .unwrap();
    assert!(!tree.lines().contains("Footage"), "{}", tree.lines());
    // Nor can the window click in it, or keep what it heard.
    ws.send("shell", &disk, "again".into());
    assert!(ws.take_outbox().is_empty());
    assert!(!ws.problems().is_empty());
    let state = ws.slot(&disk).unwrap().state().unwrap();
    assert!(!format!("{state:?}").contains("Footage"));
}

#[test]
fn it_says_when_nothing_is_there_and_goes_back_where_it_was() {
    let (_user, mut ws, disk) = open();
    hear(&mut ws, &disk, map([("missing", "~".into())]));
    assert!(shown(&ws, &disk).contains("It is not there"));
    hear(&mut ws, &disk, told());
    hear(&mut ws, &disk, map([("map", false.into())]));
    assert!(shown(&ws, &disk).contains("Show It Again"));
    let again = act(&mut ws, &disk, "look".into());
    assert_eq!(again[0].get("focus"), Some(&"/home/me/Movies".into()));
}

/// `told`, with `fields` of the map replaced.
fn told_with<const N: usize>(fields: [(&'static str, Data); N]) -> Data {
    let Some(Data::Map(mut shown)) = told().get("map").cloned() else {
        panic!("a map");
    };
    for (key, value) in fields {
        shown.insert(key.into(), value);
    }
    map([("map", Data::Map(shown))])
}

#[test]
fn a_folder_picked_has_a_ring_though_it_is_drawn_as_boxes() {
    let (_user, mut ws, disk) = open();
    let Data::Map(mut folder) = entry("Footage", 412, true) else {
        panic!("a tile");
    };
    folder.insert("header".into(), map([("height", 0.1.into())]));
    let tiles = Data::List(vec![Data::Map(folder)]);
    hear(&mut ws, &disk, told_with([("tiles", tiles)]));
    assert!(!shown(&ws, &disk).contains("disk-box-ring"));
    act(&mut ws, &disk, "next".into());
    assert!(shown(&ws, &disk).contains("disk-box-ring"));
}

#[test]
fn sizes_that_may_be_wrong_say_so() {
    let (_user, mut ws, disk) = open();
    let age = 3 * 86_400;
    hear(&mut ws, &disk, told_with([("age", 60.into())]));
    assert!(!shown(&ws, &disk).contains(" ago"));
    hear(&mut ws, &disk, told_with([("age", age.into())]));
    assert!(shown(&ws, &disk).contains("measured 3 days ago"));
    let failed = [("age", 60.into()), ("freshness", "error".into())];
    hear(&mut ws, &disk, told_with(failed));
    let view = shown(&ws, &disk);
    assert!(view.contains("could not be measured again") && view.contains("measured 1 min ago"));
    hear(&mut ws, &disk, told_with([("state", "error".into())]));
    let view = shown(&ws, &disk);
    assert!(view.contains("can't be opened") && view.contains("533 GiB"));
}

#[test]
fn what_may_hold_work_is_not_said_to_be_free() {
    let (_user, mut ws, disk) = open();
    let finding = |kind: &str, path: &str| {
        map([
            ("name", "x".into()),
            ("path", path.into()),
            ("kind", kind.into()),
            ("reason", format!("reason of {kind}").into()),
            ("bytes_label", "9 GiB".into()),
        ])
    };
    let findings = Data::List(vec![
        finding("worktrees", "/home/me/Movies/trees"),
        finding("stale_experiments", "/home/me/Movies/tries"),
        finding("trash", r"C:\Users\me\code\bin"),
    ]);
    hear(&mut ws, &disk, told_with([("findings", findings)]));
    let view = shown(&ws, &disk);
    assert!(!view.contains("reason of") && view.contains("In the trash"));
    // The folder it is in and its name, on Windows too.
    assert!(view.contains(r#""code\\bin""#), "{view}");
}
