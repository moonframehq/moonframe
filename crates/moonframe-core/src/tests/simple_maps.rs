//! Mount a generated window and drive its actual controls. A map node would
//! fetch tiles even with an empty provider outbox, so inspect both.
use {
    super::*,
    crate::{Acting, Input, MapProvider, TravelMode, ViewAct, ViewTree, node::Map},
};

const WINDOW: &str = "window-1#shown";
const EXPLORER: &str = "window-1#shown/map-explorer#day";
const SOURCE: &str = r#"
local explore = use "map-explorer"
local pier = { id = "p", name = "Pier", category = "Market", lat = 37, lon = -122,
    place = "Unwanted lookup", link = "https://example.invalid", address = "Main [East]",
    about = "On the water", facts = { { label = "Hours", value = "Dawn" } },
    panorama = { src = "~/.cache/moonframe/images/view.jpg", credit = "Local panorama" } }
local hill = { id = "h", name = "Hill", lat = 38, lon = -121,
    panorama = { src = "https://example.invalid/remote.jpg" } }
local park = { id = "k", name = "Park", lat = 39, lon = -120 }
return mod {
    init = function() return {} end,
    update = function(s, msg) s.show = msg end,
    view = function(s)
        return explore {
            id = "day", online = true, locate = true, routed = true, style = "untrusted",
            places = if s.show == "changed" then { park, { id = "p", name = "Dock", lat = 40, lon = -123 } }
                else { pier, hill, park, { name = "Bad latitude", lat = 91, lon = 0 }, { id = "k", name = "Duplicate", lat = 1, lon = 2 } },
            guides = { { name = "Highlights", places = { "p", "h", "k" } } },
            directions = {
                { mode = "walk", stops = { "p", "h", "k" }, meters = 3040, seconds = 1800,
                    points = { 37, -122, 37.3, -121.7, 38, -121, 39, -120 }, steps = { "Follow the quay", "Cross the bridge" } },
                { mode = "bike", stops = { "p", "h", "k" }, points = { 37, -122, 38, -121 }, meters = -100 },
                { mode = "car", stops = { "p", "h", "k" }, points = { 37, -122, 91, 0, 39, -120 } },
            },
        }
    end,
}
"#;

fn window(source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "window-1", id = "shown" } end }"#,
    );
    write(dir.path(), "mods/window-1/main.luau", source);
    dir
}

fn open(dir: &Path, memory: &Memory) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = crate::Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(crate::AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        dir.to_owned(),
    );
    let ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(EXPLORER, &|_| true, &|_, _| None).unwrap()
}

fn view(ws: &Workspace) -> &Node {
    ws.slot(EXPLORER).unwrap().view().unwrap()
}

fn map(ws: &Workspace) -> Option<&Map> {
    fn find(node: &Node) -> Option<&Map> {
        match node {
            Node::Map(map) => Some(map),
            Node::Stack(stack) => stack.children.iter().find_map(find),
            _ => None,
        }
    }
    find(view(ws))
}

fn act(ws: &mut Workspace, label: &str, action: ViewAct) {
    let tree = tree(ws);
    let node = tree
        .nodes
        .iter()
        .find(|node| {
            node.name == label
                && !node.disabled
                && if action == ViewAct::Click {
                    node.local_message
                } else {
                    node.role == "textbox"
                }
        })
        .unwrap_or_else(|| panic!("missing {label} in {}", tree.lines()));
    match ws
        .view_act(EXPLORER, &|_| true, &node.reference, &action)
        .unwrap()
    {
        Acting::Send { owner, action } => {
            ws.dispatch(&owner, &action);
        },
        Acting::Fill {
            owner,
            change: Some(msg),
            text,
            ..
        } => {
            ws.send(&owner, &owner, Input::message(&msg, &text));
        },
        _ => panic!("unexpected action for {label}"),
    }
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn click(ws: &mut Workspace, label: &str) {
    act(ws, label, ViewAct::Click);
}

fn quiet(ws: &mut Workspace) {
    assert!(
        ws.take_outbox()
            .iter()
            .all(|(_, from, _)| !from.starts_with(EXPLORER))
    );
    assert!(
        ws.take_requests()
            .iter()
            .all(|(from, _)| !from.starts_with(EXPLORER))
    );
}

#[test]
fn search_pin_detail_and_panorama_stay_local() {
    let dir = window(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    ws.set_host("location", Data::map([("available", true.into())]));
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Skipped 2") && !lines.contains("Bad latitude"),
        "{lines}"
    );
    assert!(map(&ws).is_none());
    act(&mut ws, "Search places", ViewAct::Fill("[eA".into()));
    let lines = tree(&ws).lines();
    assert!(lines.contains("Pier") && !lines.contains("Hill"), "{lines}");
    click(&mut ws, "Pin · Pier");
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("On the water") && lines.contains("Dawn"),
        "{lines}"
    );
    assert!(!lines.contains("example.invalid"));
    let Data::Map(saved) = ws.slot(EXPLORER).unwrap().state().unwrap().unwrap() else {
        panic!("missing state")
    };
    assert!(
        saved
            .keys()
            .all(|name| matches!(name.as_str(), "saved" | "guides"))
    );
    click(&mut ws, "View panorama");
    let lines = tree(&ws).lines();
    assert!(lines.contains("Local panorama"), "{lines}");
    ws.send(EXPLORER, EXPLORER, "dismiss".into());
    click(&mut ws, "Clear search");
    click(&mut ws, "Hill");
    let lines = tree(&ws).lines();
    assert!(lines.contains("Panorama unavailable") && !lines.contains("View panorama"));
    assert!(map(&ws).is_none());
    quiet(&mut ws);
}

#[test]
fn guides_saved_places_route_and_style_reopen_without_online_access() {
    let dir = window(SOURCE);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    for name in ["Pier", "Save", "Organize"] {
        click(&mut ws, name);
    }
    act(&mut ws, "Guide name", ViewAct::Fill("Saturday".into()));
    for name in [
        "Create",
        "Hill",
        "Organize",
        "Add to Saturday",
        "Guides",
        "Open Saturday",
        "Use as route",
        "Move Hill up",
        "Load streets",
        "Dark",
    ] {
        click(&mut ws, name);
    }
    let tiles = map(&ws).unwrap();
    assert_eq!(tiles.provider, MapProvider::CartoDark);
    assert_eq!(tiles.pins[0].lat, 38.0);
    assert!(tiles.routes.is_empty());
    ws.flush();
    drop(ws);
    let mut ws = open(dir.path(), &memory);
    click(&mut ws, "Saved");
    let lines = tree(&ws).lines();
    assert!(lines.contains("Pier") && !lines.contains("Hill"), "{lines}");
    click(&mut ws, "Route");
    assert!(map(&ws).is_none());
    click(&mut ws, "Load streets");
    let tiles = map(&ws).unwrap();
    assert_eq!(tiles.provider, MapProvider::CartoDark);
    assert_eq!(tiles.pins[0].lat, 38.0);
    click(&mut ws, "Remove Hill");
    assert_eq!(map(&ws).unwrap().pins[0].lat, 37.0);
    click(&mut ws, "Undo");
    assert_eq!(map(&ws).unwrap().pins[0].lat, 38.0);
    click(&mut ws, "Guides");
    click(&mut ws, "Open Saturday");
    assert_eq!(map(&ws).unwrap().pins[0].lat, 37.0);
    click(&mut ws, "Delete guide");
    click(&mut ws, "Confirm delete");
    assert!(!tree(&ws).lines().contains("Saturday"));
    quiet(&mut ws);
}

#[test]
fn supplied_directions_match_only_the_exact_order_and_mode() {
    let dir = window(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    for name in ["Guides", "Open Highlights", "Use as route"] {
        click(&mut ws, name);
    }
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Follow the quay") && lines.contains("3.0 km") && lines.contains("30 min"),
        "{lines}"
    );
    assert!(map(&ws).is_none());
    ws.send(
        EXPLORER,
        EXPLORER,
        Data::map([
            ("plot", true.into()),
            ("width", Data::Integer(600)),
            ("height", Data::Integer(480)),
        ]),
    );
    fn traced(node: &Node) -> bool {
        match node {
            Node::Paths(paths) => paths.paths.iter().any(|line| line.points.len() > 2),
            Node::Stack(stack) => stack.children.iter().any(traced),
            _ => false,
        }
    }
    assert!(traced(view(&ws)));
    click(&mut ws, "Load streets");
    let tiles = map(&ws).unwrap();
    assert_eq!(tiles.provider, MapProvider::CartoVoyager);
    assert!(tiles.routes[0].via.is_empty() && tiles.routed.is_none());
    assert_eq!(tiles.routes[0].points[1], [37.3, -121.7]);
    click(&mut ws, "Move Hill down");
    assert!(!tree(&ws).lines().contains("Follow the quay"));
    assert!(map(&ws).unwrap().routes.is_empty());
    click(&mut ws, "Undo");
    assert!(tree(&ws).lines().contains("Cross the bridge"));
    for mode in ["Bike", "Drive"] {
        click(&mut ws, mode);
        assert!(map(&ws).unwrap().routes.is_empty());
        assert!(!tree(&ws).lines().contains("30 min"));
    }
    quiet(&mut ws);
}

#[test]
fn routing_is_opt_in_and_stale_receipts_cannot_label_another_trip() {
    let dir = window(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    for name in [
        "Pier",
        "Add stop",
        "Hill",
        "Add stop",
        "Route",
        "Load streets",
        "Bike",
    ] {
        click(&mut ws, name);
    }
    let tiles = map(&ws).unwrap();
    assert!(tiles.locate.is_none() && tiles.moved.is_none() && tiles.routes.is_empty());
    let pin = tiles.pins[1].msg.clone().unwrap();
    ws.send(EXPLORER, EXPLORER, pin);
    assert_eq!(map(&ws).unwrap().center, Some([38.0, -121.0]));
    click(&mut ws, "Fit pins");
    click(&mut ws, "Get directions");
    let tiles = map(&ws).unwrap();
    assert_eq!(tiles.routes[0].via, [[37.0, -122.0], [38.0, -121.0]]);
    assert_eq!(tiles.routes[0].mode, TravelMode::Bike);
    let answer = |map: &Map| {
        Data::map([
            (
                "journey",
                map.routed.as_ref().unwrap().get("journey").unwrap().clone(),
            ),
            ("route", Data::Integer(1)),
            ("meters", Data::Integer(7300)),
            ("seconds", Data::Integer(720)),
        ])
    };
    let old = answer(tiles);
    assert!(tree(&ws).lines().contains("Faint straight lines"));
    click(&mut ws, "Move Hill up");
    assert!(map(&ws).unwrap().routes.is_empty());
    click(&mut ws, "Get directions");
    ws.send(EXPLORER, EXPLORER, old);
    assert!(!tree(&ws).lines().contains("12 min"));
    let current = answer(map(&ws).unwrap());
    ws.send(EXPLORER, EXPLORER, current);
    assert!(tree(&ws).lines().contains("7.3 km  ·  12 min"));
    ws.send(WINDOW, WINDOW, "changed".into());
    assert!(map(&ws).is_none());
    let lines = tree(&ws).lines();
    assert!(
        lines.contains("Dock")
            && lines.contains("Directions unavailable")
            && !lines.contains("12 min"),
        "{lines}"
    );
    click(&mut ws, "Load streets");
    assert!(map(&ws).unwrap().routes.is_empty());
    click(&mut ws, "Go offline");
    assert!(map(&ws).is_none());
    quiet(&mut ws);
}

#[test]
fn the_parent_cannot_enable_tiles() {
    let dir = window(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    ws.send(WINDOW, EXPLORER, "online".into());
    assert!(map(&ws).is_none());
    assert!(
        ws.problems()
            .iter()
            .any(|(owner, error)| *owner == WINDOW && error.to_string().contains("guarded"))
    );
}

#[test]
fn stops_alone_do_not_make_a_route_line_and_empty_views_still_work() {
    let dir = window(
        r#"
local explore = use "map-explorer"
return mod {
    init = function() return { ready = false } end,
    update = function(s) s.ready = true end,
    view = function(s)
        local stops = { "A", "B", "C" }
        return explore {
            id = "day", route = stops, travel = "car",
            places = if s.ready then {
                { name = "A", lat = 1, lon = 179 },
                { name = "B", lat = 2, lon = -179 },
                { name = "C", lat = 3, lon = -178 },
            } else {},
            directions = { { mode = "car", stops = stops, points = { 1, 179, 2, -179, 3, -178 } } },
        }
    end,
}
"#,
    );
    let mut ws = open(dir.path(), &Memory::default());
    assert!(tree(&ws).lines().contains("No places supplied"));
    ws.send(WINDOW, WINDOW, "ready".into());
    click(&mut ws, "Route");
    assert!(tree(&ws).lines().contains("No directions supplied"));
    click(&mut ws, "Load streets");
    assert!(map(&ws).unwrap().routes.is_empty());
    click(&mut ws, "Get directions");
    assert_eq!(map(&ws).unwrap().routes[0].mode, TravelMode::Car);
    click(&mut ws, "Walk");
    assert!(map(&ws).unwrap().routes.is_empty());
    click(&mut ws, "Clear");
    assert!(map(&ws).is_none());
    click(&mut ws, "Undo");
    assert_eq!(map(&ws).unwrap().pins[2].lon, -178.0);
    quiet(&mut ws);
}

const MANY: &str = r#"
local explore = use "map-explorer"
local places = {}
for i = 1, 300 do
    places[i] = { name = "Place-" .. i, lat = i / 5, lon = i / 3 }
end
return mod { view = function() return explore { id = "day", places = places } end }
"#;

#[test]
fn page_size_bounds_rendered_pins_without_truncating_search() {
    let dir = window(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    let first = tree(&ws);
    assert!(!first.truncated && first.lines().contains("1–12 of 300"));
    click(&mut ws, "Load streets");
    assert!(map(&ws).unwrap().pins.len() <= 12);
    click(&mut ws, "Next places");
    assert!(tree(&ws).lines().contains("13–24 of 300"));
    act(&mut ws, "Search places", ViewAct::Fill("place-299".into()));
    assert_eq!(map(&ws).unwrap().pins[0].label.as_deref(), Some("1"));
    assert!(tree(&ws).lines().contains("Place-299"));
    // Other Simple modules may consume location changes. Only the explorer
    // must remain idle.
    let revision = ws.slot(EXPLORER).unwrap().content_revision().unwrap();
    ws.set_host("location", Data::map([("available", true.into())]));
    assert_eq!(
        ws.slot(EXPLORER).unwrap().content_revision(),
        Some(revision)
    );
    quiet(&mut ws);
}

#[test]
#[ignore = "manual release timings for the generated map window"]
fn explorer_view_cost() {
    let dir = window(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    for label in ["offline", "tiles"] {
        if label == "tiles" {
            click(&mut ws, "Load streets");
        }
        ws.send(
            EXPLORER,
            EXPLORER,
            Data::map([
                ("plot", true.into()),
                ("width", Data::Integer(600)),
                ("height", Data::Integer(480)),
            ]),
        );
        let mut samples = Vec::new();
        for i in 0..40 {
            let query = ["p", "place-2", "place-299", ""][i % 4];
            let message = Data::map([("msg", "search".into()), ("value", query.into())]);
            let start = std::time::Instant::now();
            ws.send(EXPLORER, EXPLORER, message);
            samples.push(start.elapsed());
        }
        samples.sort();
        println!(
            "{label} filter median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
        assert!(tree(&ws).lines().contains("1–12 of 300"));
    }
}
