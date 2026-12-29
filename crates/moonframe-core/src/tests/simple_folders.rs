//! Simple's `folder-window` (`apps/simple`): what it asks the `folders`
//! provider as the user walks through their folders, and who sees them.
use super::*;

fn map<const N: usize>(fields: [(&'static str, Data); N]) -> Data {
    Data::map(fields)
}

/// A window an agent wrote, showing `/home/trip`, and its browser's name.
fn open() -> (tempfile::TempDir, Workspace, String) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"local folder_window = use "folder-window"
        return mod {
            agents = true,
            view = function() return folder_window { id = "trip", path = "/home/trip" } end,
        }"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = [
        root.join("app"),
        root.join("examples/projects"),
        root.join("examples/plugins/folder-browser"),
        root.join("apps/simple"),
        user.path().to_owned(),
    ];
    let mut ws = Workspace::open(crate::Roots::new(roots), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let out = ws.take_outbox();
    let (_, from, msg) = out.iter().find(|(to, ..)| to == "folders").unwrap();
    assert_eq!(msg, &map([("look", "/home/trip".into())]));
    (user, ws, from.clone())
}

fn listing(path: &str, entries: &[(&str, bool)]) -> (String, Data) {
    listing_at(1, path, entries)
}

fn listing_at(revision: i64, path: &str, entries: &[(&str, bool)]) -> (String, Data) {
    let entries = entries.iter().map(|(name, dir)| {
        map([
            ("name", (*name).into()),
            ("path", format!("{path}/{name}").into()),
            ("dir", (*dir).into()),
        ])
    });
    let listing = map([
        ("entries", Data::List(entries.collect())),
        ("revision", revision.into()),
    ]);
    (path.to_owned(), listing)
}

/// What the provider says while `at` is the folder open.
fn told(at: &str, preview: Option<&str>) -> Data {
    let preview = preview.map_or(Data::Nil, |path| {
        map([
            ("path", path.into()),
            ("name", "budget.csv".into()),
            ("kind", "CSV Document".into()),
            ("preview_kind", "text".into()),
            ("text", "hotel,240".into()),
        ])
    });
    let folder = map([
        ("path", at.into()),
        ("preview", preview),
        (
            "directories",
            Data::map([
                listing("/home/trip", &[("photos", true), ("budget.csv", false)]),
                listing("/home/trip/photos", &[("beach.jpg", false)]),
            ]),
        ),
    ]);
    map([
        ("folder", folder),
        ("root", "/home/trip".into()),
        ("file", Data::Nil),
    ])
}

fn hear(ws: &mut Workspace, browser: &str, msg: Data) {
    ws.send("provider:folders", browser, msg);
}

/// Sends the browser its own message; what it then asks the provider.
fn act(ws: &mut Workspace, browser: &str, msg: Data) -> Vec<Data> {
    ws.send(browser, browser, msg);
    let out = ws.take_outbox().into_iter();
    out.filter(|(to, ..)| to == "folders")
        .map(|(_, _, msg)| msg)
        .collect()
}

fn shown(ws: &Workspace, browser: &str) -> String {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    format!("{:?}", ws.slot(browser).unwrap().view().unwrap())
}

fn click(path: &str, parent: &str, index: i64, dir: bool) -> Data {
    map([
        ("pick", path.into()),
        ("parent", parent.into()),
        ("index", index.into()),
        ("dir", dir.into()),
    ])
}

#[test]
fn a_folder_opens_beside_its_own_and_a_file_shows_what_it_is() {
    let (_user, mut ws, browser) = open();
    hear(&mut ws, &browser, told("/home/trip", None));
    ws.take_outbox();
    let view = shown(&ws, &browser);
    assert!(view.contains("photos") && view.contains("budget.csv"));
    assert!(!view.contains("beach.jpg"));

    let photos = click("/home/trip/photos", "/home/trip", 1, true);
    let asked = act(&mut ws, &browser, photos);
    assert_eq!(
        asked[0].get("open_dir"),
        Some(&Data::from("/home/trip/photos"))
    );
    assert_eq!(
        asked[0].get("watch"),
        Some(&Data::List(vec!["/home/trip".into()]))
    );
    hear(&mut ws, &browser, told("/home/trip/photos", None));
    let view = shown(&ws, &browser);
    assert!(view.contains("beach.jpg") && view.contains("budget.csv"));

    // A file in the first column closes the second, and is looked at once
    // that folder's rows are there to find it in.
    let budget = click("/home/trip/budget.csv", "/home/trip", 2, false);
    let asked = act(&mut ws, &browser, budget);
    let path = Data::from("/home/trip/budget.csv");
    assert_eq!(asked[0].get("open_dir"), Some(&Data::from("/home/trip")));
    assert_eq!(asked[0].get("preview"), Some(&path));
    hear(
        &mut ws,
        &browser,
        told("/home/trip", Some("/home/trip/budget.csv")),
    );
    let view = shown(&ws, &browser);
    assert!(view.contains("hotel,240") && !view.contains("beach.jpg"));
    // Found by its row, which is what its picture is asked for by.
    let out = ws.take_outbox();
    let picture = out.iter().find_map(|(_, _, msg)| msg.get("thumbs"));
    assert_eq!(picture.unwrap().get("selected"), Some(&2.into()));
    let asked = act(&mut ws, &browser, "open".into());
    assert_eq!(asked, [map([("open", path)])]);
    // The folder is only ever shown: opening one that is an app starts it.
    let asked = act(&mut ws, &browser, "reveal".into());
    assert_eq!(asked, [map([("reveal", "/home/trip".into())])]);
}

#[test]
fn the_arrows_walk_as_in_the_finder() {
    let (_user, mut ws, browser) = open();
    hear(&mut ws, &browser, told("/home/trip", None));
    ws.take_outbox();
    let opened = |asked: &[Data]| {
        let msg = asked.first().expect("asked nothing");
        let of = |key| msg.get(key).and_then(Data::as_str).map(str::to_owned);
        (of("open_dir"), of("preview"))
    };
    let folder = |path: &str| Some(path.to_owned());

    // Down picks the first, a folder, which opens; then the file under it.
    let asked = act(&mut ws, &browser, "next".into());
    assert_eq!(opened(&asked), (folder("/home/trip/photos"), None));
    hear(&mut ws, &browser, told("/home/trip/photos", None));
    let asked = act(&mut ws, &browser, "into".into());
    assert_eq!(opened(&asked).1, folder("/home/trip/photos/beach.jpg"));
    let asked = act(&mut ws, &browser, "out".into());
    assert_eq!(opened(&asked), (folder("/home/trip/photos"), None));
    let asked = act(&mut ws, &browser, "next".into());
    let budget = folder("/home/trip/budget.csv");
    assert_eq!(opened(&asked), (folder("/home/trip"), budget));
    hear(&mut ws, &browser, told("/home/trip", None));
    ws.take_outbox();
    let asked = act(&mut ws, &browser, "previous".into());
    assert_eq!(opened(&asked), (folder("/home/trip/photos"), None));

    // Over the folder asked for, too.
    act(&mut ws, &browser, "up".into());
    let asked = act(&mut ws, &browser, "up".into());
    assert_eq!(opened(&asked), (folder("/home"), None));
}

/// The provider lets go of the picture as the list changes.
#[test]
fn a_file_stays_picked_as_its_folder_changes_until_it_is_gone() {
    let (_user, mut ws, browser) = open();
    let told = |revision, names: &[(&str, bool)]| {
        let directories = Data::map([listing_at(revision, "/home/trip", names)]);
        let folder = map([("path", "/home/trip".into()), ("directories", directories)]);
        map([("folder", folder), ("root", "/home/trip".into())])
    };
    let asked = |ws: &mut Workspace| -> Vec<Data> {
        let out = ws.take_outbox().into_iter();
        out.map(|(_, _, msg)| msg).collect()
    };
    hear(&mut ws, &browser, told(1, &[("beach.jpg", false)]));
    hear(&mut ws, &browser, told(1, &[("beach.jpg", false)]));
    let beach = click("/home/trip/beach.jpg", "/home/trip", 1, false);
    act(&mut ws, &browser, beach);
    hear(&mut ws, &browser, told(1, &[("beach.jpg", false)]));
    assert_eq!(asked(&mut ws), []);

    hear(
        &mut ws,
        &browser,
        told(2, &[("a.jpg", false), ("beach.jpg", false)]),
    );
    let out = asked(&mut ws);
    let picture = map([("selected", 2.into()), ("revision", 2.into())]);
    assert_eq!(out[1].get("thumbs"), Some(&picture));
    hear(&mut ws, &browser, told(3, &[("a.jpg", false)]));
    assert_eq!(asked(&mut ws), [map([("preview", false.into())])]);
}

/// A list too long for a frame is looked through by the provider.
#[test]
fn a_file_far_down_a_long_list_stays_picked() {
    let (_user, mut ws, browser) = open();
    let names: Vec<String> = (1..=5000).map(|at| format!("{at}.txt")).collect();
    let rows: Vec<(&str, bool)> = names.iter().map(|name| (name.as_str(), false)).collect();
    let told = |file: Data| {
        let directories = Data::map([listing("/home/trip", &rows)]);
        let folder = map([("path", "/home/trip".into()), ("directories", directories)]);
        map([
            ("folder", folder),
            ("root", "/home/trip".into()),
            ("file", file),
        ])
    };
    let asked = |ws: &mut Workspace| -> Vec<Data> {
        let out = ws.take_outbox().into_iter();
        out.map(|(_, _, msg)| msg).collect()
    };
    let path = Data::from("/home/trip/4900.txt");
    hear(&mut ws, &browser, told(path.clone()));
    asked(&mut ws);
    hear(&mut ws, &browser, told(path.clone()));
    assert_eq!(asked(&mut ws), [map([("find", path.clone())])]);

    let found = map([("found", path.clone()), ("index", 4900.into())]);
    hear(&mut ws, &browser, found);
    let out = asked(&mut ws);
    assert_eq!(out[0].get("preview"), Some(&path));
    let picture = out[1].get("thumbs").unwrap();
    assert_eq!(picture.get("selected"), Some(&4900.into()));
    let next = act(&mut ws, &browser, "next".into());
    let path = Data::from("/home/trip/4901.txt");
    assert_eq!(next[0].get("preview"), Some(&path));

    // Shown again, and the file is gone: the folder is what is left.
    hear(&mut ws, &browser, map([("folder", false.into())]));
    act(&mut ws, &browser, "look".into());
    hear(&mut ws, &browser, told(Data::Nil));
    asked(&mut ws);
    let left = map([("found", path), ("index", false.into())]);
    hear(&mut ws, &browser, left);
    assert_eq!(asked(&mut ws), [map([("preview", false.into())])]);
}

#[test]
fn neither_the_window_nor_an_agent_sees_what_is_there() {
    let (_user, mut ws, browser) = open();
    hear(&mut ws, &browser, told("/home/trip", None));
    ws.take_outbox();
    // The window offers its view to agents; the browser in it does not.
    let offered = ws.agent_views();
    assert!(offered.contains("shell") && !offered.contains(&browser));
    assert!(ws.agent_view("folder-browser").is_err());
    let tree = ws
        .view_tree("shell", &|name| offered.contains(name), &|_, _| None)
        .unwrap();
    assert!(!tree.lines().contains("budget.csv"), "{}", tree.lines());
    // Nor can the window have it open something, or keep what it heard.
    ws.send("shell", &browser, "reveal".into());
    assert!(ws.take_outbox().is_empty());
    assert!(!ws.problems().is_empty());
    let state = ws.slot(&browser).unwrap().state().unwrap();
    assert!(!format!("{state:?}").contains("budget.csv"));
}

#[test]
fn it_says_when_nothing_is_there_and_asks_again_when_told() {
    let (_user, mut ws, browser) = open();
    hear(&mut ws, &browser, map([("missing", "/home/trip".into())]));
    assert!(shown(&ws, &browser).contains("It is not there"));
    let again = [map([("look", "/home/trip".into())])];
    assert_eq!(act(&mut ws, &browser, "look".into()), again);
    hear(&mut ws, &browser, told("/home/trip", None));
    hear(&mut ws, &browser, map([("folder", false.into())]));
    assert!(shown(&ws, &browser).contains("Show It Again"));
    ws.take_outbox();
    assert_eq!(act(&mut ws, &browser, "look".into()), again);
}
