//! Maps for the readers an app names: who hears what.
#![allow(clippy::unwrap_used)]

use {
    super::*,
    std::{
        fs,
        sync::Mutex,
        thread,
        time::{Duration, Instant},
    },
};

const MAP: &str = "disk-map#a";

type Told = Arc<Mutex<Vec<(String, Value)>>>;

static REVEALED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

fn provider() -> (Maps, Handle, Told) {
    let told = Told::default();
    let log = Arc::clone(&told);
    let events: moonframe_providers::Events = Arc::new(move |event| {
        let entry = match event {
            Event::Published { data, .. } => ("app".to_owned(), to_json(&data)),
            Event::Sent { to, msg, .. } => (to, to_json(&msg)),
            _ => return,
        };
        log.lock().unwrap().push(entry);
    });
    let settings = Data::map([
        ("in_memory", true.into()),
        ("readers", Data::List(vec!["disk-map".into()])),
    ]);
    let host = Handle::new("diskmap", Path::new("."), settings, events);
    let mut maps = Maps::new(Some(|path| {
        REVEALED.lock().unwrap().push(path.to_owned());
    }));
    maps.start(&host).unwrap();
    (maps, host, told)
}

fn folder() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("films")).unwrap();
    fs::write(dir.path().join("films/trip.mov"), vec![1; 200_000]).unwrap();
    fs::write(dir.path().join("notes.txt"), vec![1; 5_000]).unwrap();
    dir
}

fn ask(key: &'static str, path: &Path) -> Data {
    Data::map([(key, path.to_str().unwrap().into())])
}

/// The last map told to `to`, once it is measured.
fn measured(maps: &mut Maps, host: &Handle, told: &Told, to: &str) -> Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        maps.tick(host);
        if !maps.needs_tick() {
            let told = told.lock().unwrap();
            let last = told.iter().rev().find(|(name, _)| name == to).unwrap();
            assert_eq!(last.1["map"]["state"], "ready");
            return last.1["map"].clone();
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("not measured in time");
}

#[test]
fn a_reader_alone_hears_its_map() {
    let dir = folder();
    let (mut maps, host, told) = provider();
    assert!(!maps.needs_tick());
    maps.receive(&host, MAP, ask("look", dir.path()));
    let map = measured(&mut maps, &host, &told, MAP);
    assert_eq!(map["nodes"][0]["name"], "films");
    assert_eq!(map["total"]["files"], 2);
    let told = told.lock().unwrap();
    let published: Vec<_> = told.iter().filter(|(to, _)| to != MAP).collect();
    assert_eq!(published, [&(
        "app".to_owned(),
        serde_json::json!({ "available": true })
    )]);
}

#[test]
fn groups_stand_apart_and_each_box_says_which_it_is_in() {
    let dir = folder();
    fs::write(dir.path().join("song.flac"), vec![1; 90_000]).unwrap();
    let (mut maps, host, told) = provider();
    let mut look = ask("look", dir.path());
    if let Data::Map(fields) = &mut look {
        fields.insert("groups".into(), true.into());
    }
    maps.receive(&host, MAP, look);
    let map = measured(&mut maps, &host, &told, MAP);
    let tiles = map["tiles"].as_array().unwrap();
    let tile = |name: &str| tiles.iter().find(|tile| tile["name"] == name).unwrap();
    assert_eq!(tile("films")["header"]["px_h"], 24.0);
    assert_eq!(tile("films")["group"], 1);
    assert_eq!(tile("trip.mov")["group"], 1);
    assert_eq!(tile("song.flac")["group"], 2);
}

#[test]
fn nobody_else_may_ask() {
    let dir = folder();
    let (mut maps, host, told) = provider();
    for other in ["window-7#shown", "shell", "window-7/disk-map#a"] {
        maps.receive(&host, other, ask("look", dir.path()));
        maps.receive(&host, other, ask("scan", dir.path()));
    }
    assert!(maps.open.is_empty() && !maps.needs_tick());
    assert_eq!(told.lock().unwrap().len(), 1);
}

#[test]
fn it_goes_into_a_folder_and_back_there_when_asked_again() {
    let dir = folder();
    let films = dir.path().canonicalize().unwrap().join("films");
    let (mut maps, host, told) = provider();
    maps.receive(&host, MAP, ask("look", dir.path()));
    measured(&mut maps, &host, &told, MAP);
    maps.receive(&host, MAP, ask("focus", &films));
    let inside = measured(&mut maps, &host, &told, MAP);
    assert_eq!(inside["nodes"][0]["name"], "trip.mov");
    assert_eq!(inside["breadcrumbs"].as_array().unwrap().len(), 2);

    let mut again = ask("look", dir.path());
    if let Data::Map(fields) = &mut again {
        fields.insert("focus".into(), films.to_str().unwrap().into());
    }
    maps.receive(&host, MAP, again);
    let back = measured(&mut maps, &host, &told, MAP);
    assert_eq!(back["focus"], films.to_str().unwrap());
    assert_eq!(back["root"], inside["root"]);

    // Measured again from the top, it stays there too.
    let root = inside["root"].as_str().unwrap();
    let mut again = ask("rescan", Path::new(root));
    if let Data::Map(fields) = &mut again {
        fields.insert("focus".into(), films.to_str().unwrap().into());
    }
    maps.receive(&host, MAP, again);
    let back = measured(&mut maps, &host, &told, MAP);
    assert_eq!(back["focus"], films.to_str().unwrap());
    assert_eq!(back["root"], root);
}

#[test]
fn it_reveals_only_what_is_in_the_map() {
    let dir = folder();
    let root = dir.path().canonicalize().unwrap();
    let (mut maps, host, told) = provider();
    maps.receive(&host, MAP, ask("look", &root));
    measured(&mut maps, &host, &told, MAP);
    maps.receive(&host, MAP, ask("reveal", Path::new("/etc/hosts")));
    maps.receive(&host, MAP, ask("reveal", &root.join("notes.txt")));
    let deadline = Instant::now() + Duration::from_secs(10);
    while REVEALED.lock().unwrap().is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(*REVEALED.lock().unwrap(), [root.join("notes.txt")]);
}

#[test]
fn the_one_used_longest_ago_makes_room_and_says_so() {
    let dir = folder();
    let (mut maps, host, told) = provider();
    let name = |at: usize| format!("disk-map#{at}");
    for at in 0..MOST {
        maps.receive(&host, &name(at), ask("look", dir.path()));
    }
    // The first is used again, so the second goes.
    maps.receive(&host, &name(0), Data::map([("max_depth", 1.into())]));
    maps.receive(&host, &name(MOST), ask("look", dir.path()));
    assert_eq!(maps.open.len(), MOST);
    let closed = (name(1), serde_json::json!({ "map": false }));
    assert!(told.lock().unwrap().contains(&closed));
    // A window that closes takes its own with it.
    maps.receive(&host, "", Data::map([("closed", true.into())]));
    assert!(maps.open.is_empty() && !maps.needs_tick());
}

#[test]
fn it_says_when_nothing_is_there() {
    let (mut maps, host, told) = provider();
    for missing in ["/nowhere/at/all", "relative", ""] {
        maps.receive(&host, MAP, Data::map([("look", missing.into())]));
        let told = told.lock().unwrap();
        assert_eq!(told.last().unwrap().1["missing"], missing);
    }
    assert!(maps.open.is_empty());
}

#[test]
fn measuring_again_keeps_the_map_until_it_is_done_or_stopped() {
    let dir = folder();
    let films = dir.path().canonicalize().unwrap().join("films");
    let (mut maps, host, told) = provider();
    maps.receive(&host, MAP, ask("look", dir.path()));
    let before = measured(&mut maps, &host, &told, MAP);
    fs::write(films.join("new.mov"), vec![1; 300_000]).unwrap();
    // As if some of it could not be read.
    maps.open[0].map.scan_errors = 3;
    maps.open[0].map.error_samples = vec!["films/locked".to_owned()];
    let again = Data::map([
        ("rescan", dir.path().to_str().unwrap().into()),
        ("focus", films.to_str().unwrap().into()),
    ]);
    maps.receive(&host, MAP, again.clone());
    let now = told.lock().unwrap().last().unwrap().1["map"].clone();
    assert_eq!(now["scanning"], true);
    assert_eq!(now["focus"], films.to_str().unwrap());
    assert_eq!(now["total"]["files"], 1);

    maps.receive(&host, MAP, Data::map([("cancel", true.into())]));
    let stopped = told.lock().unwrap().last().unwrap().1["map"].clone();
    assert_eq!(stopped["state"], "ready");
    assert_eq!(stopped["freshness"], "cached");
    assert_eq!(stopped["errors"], 3);
    assert_eq!(stopped["error_samples"][0], "films/locked");
    assert_eq!(stopped["scanned_at"], before["scanned_at"]);
    assert_eq!(stopped["total"]["files"], 1);

    maps.receive(&host, MAP, again);
    let after = measured(&mut maps, &host, &told, MAP);
    assert_eq!(after["focus"], films.to_str().unwrap());
    assert_eq!(after["total"]["files"], 2);
    assert_eq!(after["errors"], 0);
}

#[test]
fn a_folder_gone_since_leaves_the_map_and_says_why() {
    let dir = folder();
    let films = dir.path().join("films");
    let (mut maps, host, told) = provider();
    maps.receive(&host, MAP, ask("look", dir.path()));
    let before = measured(&mut maps, &host, &told, MAP);
    fs::remove_dir_all(&films).unwrap();
    maps.receive(&host, MAP, ask("focus", &films));
    let last = || told.lock().unwrap().last().unwrap().1["map"].clone();
    let gone = last();
    assert_eq!(gone["state"], "error");
    assert_eq!(gone["freshness"], before["freshness"]);
    assert_eq!(gone["total"], before["total"]);
    // Going elsewhere is right again.
    maps.receive(&host, MAP, ask("focus", dir.path()));
    assert_eq!(last()["state"], "ready");
    assert!(last()["error"].is_null());
}

/// Six agents' worktrees, each larger than the one cache there is.
#[test]
fn what_may_hold_work_does_not_crowd_out_what_can_be_freed() {
    use {
        crate::layout::{TreeViewInput, ViewConfig, build_tree_view},
        disktree_core::tree::{Draft, Metric, NodeKind, Tree},
    };
    let dir = |name: &str, children| {
        let mut dir = Draft::directory(name);
        dir.children = children;
        dir
    };
    let file = |size: u64| Draft::entry("x", NodeKind::File, size << 30);
    let mut children: Vec<_> = (0..6)
        .map(|at| {
            let tree = dir("a", vec![file(9)]);
            dir(&format!("repo-{at}"), vec![dir("worktrees", vec![tree])])
        })
        .collect();
    children.push(dir(".cache", vec![file(1)]));
    let tree = Tree::from_draft(&dir("me", children), Metric::Bytes);
    let kinds = |reclaimable| {
        let home = Path::new("/home/me");
        let view = build_tree_view(TreeViewInput {
            tree: &tree,
            root: home,
            focus: home,
            config: ViewConfig {
                reclaimable,
                ..ViewConfig::default()
            },
            now_unix: 0,
        });
        let kinds = view.findings.iter().map(|found| found["kind"].clone());
        kinds.collect::<Vec<_>>()
    };
    assert_eq!(kinds(true), ["regenerable"]);
    // Cabinet says "worth a look", and keeps the largest of all.
    assert_eq!(kinds(false), ["worktrees"; 6]);
}
