//! `cluster-map`, `system-map` and `activity-timeline`: where they put
//! things, and what using them does.

use {
    super::*,
    crate::{Paths, Stack},
    std::time::Instant,
};

const CLUSTER: &str = include_str!("../../../../app/components/cluster-map.luau");
const SYSTEM: &str = include_str!("../../../../app/components/system-map.luau");
const NOTES: &str = include_str!("../../../../app/components/map-notes.luau");
const TIMELINE: &str = include_str!("../../../../app/components/activity-timeline.luau");

/// A mod that draws `name` with `props`, notes what it hears, and passes what
/// it was told last back as `told`.
fn open(name: &str, props: &str) -> (tempfile::TempDir, Workspace, String) {
    let source = format!(
        r#"
local shown = use "{name}"
return mod {{
  init = function() return {{ heard = {{}} }} end,
  update = function(state, msg) table.insert(state.heard, msg) end,
  view = function(state, app)
    local told = state.heard[#state.heard] or {{}}
    return shown {{ id = "it", {props} }}
  end,
}}
"#
    );
    let dir = app(&[("office", &source)]);
    for (name, source) in [
        ("cluster-map", CLUSTER),
        ("map-notes", NOTES),
        ("system-map", SYSTEM),
        ("activity-timeline", TIMELINE),
    ] {
        write(dir.path(), &format!("components/{name}.luau"), source);
    }
    let mut ws = Workspace::open(dir.path(), false);
    let key = format!("office/{name}#it");
    tell(&mut ws, &key, &[
        ("measured", true.into()),
        ("width", Data::Integer(1000)),
        ("height", Data::Integer(700)),
    ]);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws, key)
}

fn tell(ws: &mut Workspace, key: &str, fields: &[(&str, Data)]) {
    let msg = Data::Map(
        fields
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect(),
    );
    ws.send(key, key, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

fn heard(ws: &Workspace) -> Vec<Data> {
    match ws
        .slot("office")
        .unwrap()
        .state()
        .unwrap()
        .unwrap()
        .get("heard")
    {
        Some(Data::List(heard)) => heard.to_vec(),
        _ => Vec::new(),
    }
}

fn each<'a>(node: &'a Node, stacks: &mut Vec<&'a Stack>, paths: &mut Vec<&'a Paths>) {
    match node {
        Node::Paths(found) => paths.push(found),
        Node::Stack(stack) => {
            stacks.push(stack);
            for child in &stack.children {
                each(child, stacks, paths);
            }
        },
        _ => {},
    }
}

/// Left, top, width and height of everything of `class`.
fn boxes(ws: &Workspace, key: &str, class: &str) -> Vec<[f32; 4]> {
    let (mut stacks, mut paths) = (Vec::new(), Vec::new());
    each(
        ws.slot(key).unwrap().view().unwrap(),
        &mut stacks,
        &mut paths,
    );
    stacks
        .iter()
        .filter(|stack| stack.look.class.iter().any(|each| each == class))
        .map(|stack| {
            let float = stack.frame.float.unwrap();
            [
                float.left.unwrap(),
                float.top.unwrap(),
                stack.frame.width.unwrap(),
                stack.frame.height.unwrap(),
            ]
        })
        .collect()
}

/// The lines that end in an arrow.
fn arrows(ws: &Workspace, key: &str) -> Vec<Vec<[f32; 2]>> {
    let (mut stacks, mut paths) = (Vec::new(), Vec::new());
    each(
        ws.slot(key).unwrap().view().unwrap(),
        &mut stacks,
        &mut paths,
    );
    paths
        .iter()
        .flat_map(|paths| &paths.paths)
        .filter(|line| line.arrow.is_some())
        .map(|line| line.points.clone())
        .collect()
}

/// Four groups of `count` bubbles, one of them live, linked across.
fn groups(count: usize) -> String {
    format!(
        r#"groups = (function()
      local out = {{}}
      for g = 1, 4 do
        local bubbles = {{}}
        for n = 1, {count} do
          bubbles[n] = {{ id = `{{g}}-{{n}}`, label = `Piece {{n}}`, size = 1 + (n * n * 7 + g) % 23, live = n == 5 }}
        end
        out[g] = {{ id = `g{{g}}`, label = `Group {{g}}`, bubbles = bubbles }}
      end
      return out
    end)(),
    links = {{ {{ from = "g1", to = "2-3" }}, {{ from = "3-1", to = "nobody" }} }},
    selected = told.select,"#
    )
}

#[test]
fn bubbles_never_overlap_and_stay_in_their_group() {
    let (_dir, ws, key) = open("cluster-map", &groups(60));
    let rings = boxes(&ws, &key, "cluster-map-ring");
    let dots = boxes(&ws, &key, "cluster-map-dot");
    assert_eq!((rings.len(), dots.len()), (4, 4 * 61));
    let round =
        |[left, top, width, _]: [f32; 4]| (left + width / 2.0, top + width / 2.0, width / 2.0);
    let apart = |a: [f32; 4], b: [f32; 4]| {
        let ((ax, ay, ar), (bx, by, br)) = (round(a), round(b));
        (ax - bx).hypot(ay - by) - ar - br
    };
    for (index, dot) in dots.iter().enumerate() {
        for other in &dots[index + 1..] {
            assert!(apart(*dot, *other) > 0.0, "{dot:?} over {other:?}");
        }
        let (x, y, r) = round(rings[index / 61]);
        let (dx, dy, dr) = round(*dot);
        assert!((x - dx).hypot(y - dy) + dr <= r, "{dot:?} out of its ring");
    }
    for (index, ring) in rings.iter().enumerate() {
        for other in &rings[index + 1..] {
            assert!(apart(*ring, *other) > 0.0, "{ring:?} over {other:?}");
        }
        // Fitted: all of it shows.
        let [left, top, width, height] = *ring;
        assert!(left >= 0.0 && top >= 0.0 && left + width <= 1000.0 && top + height <= 700.0);
    }
}

#[test]
fn one_thing_or_none_is_a_map_too() {
    for groups in [
        "groups = {}",
        r#"groups = { { id = "a", label = "A" } }"#,
        r#"groups = { { id = "a", label = "A", bubbles = { { id = "b", size = 0 } } }, { id = "c", label = "C" } }"#,
    ] {
        open("cluster-map", groups);
    }
    for places in ["places = {}", r#"places = { { id = "a", title = "A" } }"#] {
        open("system-map", places);
    }
    open("activity-timeline", "series = {}, buckets = {}");
}

#[test]
fn the_map_pans_and_zooms_and_a_click_picks() {
    let (_dir, mut ws, key) = open("cluster-map", &groups(12));
    let first = boxes(&ws, &key, "cluster-map-ring")[0];
    let canvas = |phase: &str, dx: i64| {
        vec![
            ("canvas", true.into()),
            ("phase", phase.into()),
            ("dx", Data::Integer(dx)),
            ("dy", Data::Integer(0)),
        ]
    };
    for (phase, dx) in [("down", 0), ("move", 50), ("move", 120), ("up", 120)] {
        tell(&mut ws, &key, &canvas(phase, dx));
    }
    let panned = boxes(&ws, &key, "cluster-map-ring")[0];
    assert!(
        (panned[0] - first[0] - 120.0).abs() < 0.01,
        "{first:?} {panned:?}"
    );
    tell(&mut ws, &key, &[("zoom_by", Data::Integer(2))]);
    assert!((boxes(&ws, &key, "cluster-map-ring")[0][2] - first[2] * 2.0).abs() < 0.01);
    tell(&mut ws, &key, &[("fit", true.into())]);
    assert_eq!(boxes(&ws, &key, "cluster-map-ring")[0], first);
    tell(&mut ws, &key, &[("pick", "2-3".into())]);
    assert_eq!(heard(&ws), [Data::map([("select", "2-3".into())])]);
}

/// Five places in three columns, every kind of card, and a line from each
/// card to each other one.
const PLACES: &str = r#"places = {
      { id = "p1", title = "One", sections = { { items = {
        { id = "a", title = "A", points = { 1, 2, 3 } }, { id = "b", title = "B" }, { id = "c", title = "C" } } } } },
      { id = "p2", title = "Two", sections = { { title = "Top", items = {
        { id = "d", title = "D", wide = true }, { id = "e", title = "E" } } }, { items = { { id = "f", title = "F" }, { id = "g", title = "G", store = true } } } } },
      { id = "p3", title = "Three", sections = { { items = { { id = "h", title = "H" }, { id = "i", title = "I", wide = true } } } } },
      { id = "p4", title = "Four", off = true, sections = { { items = { { id = "j", title = "J" }, { id = "k", title = "K" } } } } },
      { id = "p5", title = "Five", sections = { { items = { { id = "l", title = "L" }, { id = "m", title = "M" } } } } },
    },
    links = (function()
      local out, all = {}, string.split("a b c d e f g h i j k l m", " ")
      for _, from in all do
        for _, to in all do
          if from ~= to then
            table.insert(out, { from = from, to = to, kind = "dotted" })
          end
        end
      end
      return out
    end)(),
    loops = { { id = "round", items = { "a", "e", "l" } } },
    selected = told.select,"#;

#[test]
fn no_line_crosses_a_card() {
    let (_dir, mut ws, key) = open("system-map", PLACES);
    tell(&mut ws, &key, &[("fit", true.into())]);
    let cards = boxes(&ws, &key, "system-map-card");
    let lines = arrows(&ws, &key);
    assert_eq!((cards.len(), lines.len()), (13, 13 * 12));
    for line in &lines {
        for pair in line.windows(2) {
            let ([ax, ay], [bx, by]) = (pair[0], pair[1]);
            assert!(
                (ax - bx).abs() < 0.01 || (ay - by).abs() < 0.01,
                "a slanted line: {line:?}"
            );
            for [left, top, width, height] in &cards {
                let inside = ax.max(bx) > left + 0.5
                    && ax.min(bx) < left + width - 0.5
                    && ay.max(by) > top + 0.5
                    && ay.min(by) < top + height - 0.5;
                assert!(!inside, "{line:?} crosses the card at {left}, {top}");
            }
        }
        // It starts and ends on the edge of a card.
        for [x, y] in [line[0], line[line.len() - 1]] {
            assert!(
                cards.iter().any(|[left, top, width, height]| {
                    let (dx, dy) = (x - left, y - top);
                    let on = |at: f32, size: f32| at.abs() < 0.01 || (at - size).abs() < 0.01;
                    (-0.01..=height + 0.01).contains(&dy)
                        && (-0.01..=width + 0.01).contains(&dx)
                        && (on(dx, *width) || on(dy, *height))
                }),
                "{line:?} ends in the open"
            );
        }
    }
}

#[test]
fn a_narrow_map_has_fewer_columns_and_shows_them_whole() {
    let (_dir, mut ws, key) = open("system-map", PLACES);
    for (width, columns) in [(1400, 3), (1000, 3), (716, 2), (420, 1)] {
        tell(&mut ws, &key, &[
            ("measured", true.into()),
            ("width", Data::Integer(width)),
            // Tall enough for all, as cards out of sight are not drawn.
            ("height", Data::Integer(2000)),
        ]);
        let places = boxes(&ws, &key, "system-map-place");
        assert_eq!(places.len(), 5, "{width}");
        let lefts: std::collections::BTreeSet<i32> = places
            .iter()
            .map(|[left, ..]| left.round() as i32)
            .collect();
        assert_eq!(lefts.len(), columns, "{width}: {places:?}");
        for [left, _, wide, _] in places {
            assert!(
                left >= 0.0 && left + wide <= width as f32,
                "{width}: {left}"
            );
        }
    }
}

#[test]
fn no_line_is_left_out_however_many_there_are() {
    let props = r#"places = (function()
      local out = {}
      for p = 1, 6 do
        local items = {}
        for n = 1, 5 do items[n] = { id = `{p}-{n}`, title = `Card {n}` } end
        out[p] = { id = `p{p}`, title = `Place {p}`, sections = { { items = items } } }
      end
      return out
    end)(),
    links = (function()
      local out = {}
      for a = 0, 29 do
        for b = 0, 29 do
          if a ~= b then
            table.insert(out, { from = `{a // 5 + 1}-{a % 5 + 1}`, to = `{b // 5 + 1}-{b % 5 + 1}` })
          end
        end
      end
      return out
    end)(),"#;
    let (_dir, ws, key) = open("system-map", props);
    assert_eq!(arrows(&ws, &key).len(), 30 * 29);
}

#[test]
fn a_picked_card_or_loop_lights_its_lines() {
    let (_dir, mut ws, key) = open("system-map", PLACES);
    let bright = |ws: &Workspace| {
        let (mut stacks, mut paths) = (Vec::new(), Vec::new());
        each(
            ws.slot(&key).unwrap().view().unwrap(),
            &mut stacks,
            &mut paths,
        );
        paths
            .iter()
            .map(|paths| {
                paths
                    .paths
                    .iter()
                    .filter(|line| line.arrow.is_some())
                    .count()
            })
            .filter(|count| *count > 0)
            .collect::<Vec<_>>()
    };
    assert_eq!(bright(&ws), [156]);
    // To and from each of the twelve others.
    tell(&mut ws, &key, &[("pick", "a".into())]);
    assert_eq!(bright(&ws), [132, 24]);
    // Among its three.
    ws.send("office", "office", Data::map([("select", "round".into())]));
    assert_eq!(bright(&ws), [150, 6]);
}

/// Two cards with something to say about, and room for it under them.
const NOTED: &str = r#"places = { { id = "p", title = "P", sections = { { items = {
      { id = "a", title = "A", value = "36", tone = "warning", points = { 1, 2 } },
      { id = "b", title = "B", value = "2", reading = "failed", points = { 1, 2 } },
      { id = "c", title = "C", value = "9", reading = "old" }, { id = "d", title = "D" } } } } } },
    notes = { { id = "b", text = "Two of three stopped at 10:20." }, { id = "a", text = "Usually under 3." }, { id = "gone", text = "No such card." } },"#;

/// What says something to who can't see the map, by class.
fn labels(ws: &Workspace, key: &str, class: &str) -> Vec<String> {
    let (mut stacks, mut paths) = (Vec::new(), Vec::new());
    each(
        ws.slot(key).unwrap().view().unwrap(),
        &mut stacks,
        &mut paths,
    );
    stacks
        .iter()
        .filter(|stack| stack.look.class.iter().any(|each| each == class))
        .filter_map(|stack| stack.extras.accessibility_label.clone())
        .map(|label| label.to_string())
        .collect()
}

/// Left, top and width of each open note.
fn open_notes(ws: &Workspace, key: &str) -> Vec<[f32; 3]> {
    let (mut stacks, mut paths) = (Vec::new(), Vec::new());
    each(
        ws.slot(key).unwrap().view().unwrap(),
        &mut stacks,
        &mut paths,
    );
    stacks
        .iter()
        .filter(|stack| stack.look.class.iter().any(|each| each == "map-note"))
        .map(|stack| {
            let float = stack.frame.float.unwrap();
            [
                float.left.unwrap(),
                float.top.unwrap(),
                stack.frame.width.unwrap(),
            ]
        })
        .collect()
}

#[test]
fn a_pin_opens_the_words_of_its_note() {
    let (_dir, mut ws, key) = open("system-map", NOTED);
    assert_eq!(labels(&ws, &key, "map-note-pin"), [
        "1. B: Two of three stopped at 10:20.",
        "2. A: Usually under 3."
    ]);
    assert_eq!(labels(&ws, &key, "system-map-card"), [
        "A 36",
        "B, can't be read",
        "C 9, old reading",
        "D"
    ]);
    assert!(open_notes(&ws, &key).is_empty());
    let click = |ws: &mut Workspace, n| tell(ws, &key, &[("note", Data::Integer(n))]);
    click(&mut ws, 1);
    let first = open_notes(&ws, &key);
    assert_eq!(first.len(), 1);
    click(&mut ws, 2);
    assert_eq!(open_notes(&ws, &key).len(), 1);
    assert_ne!(open_notes(&ws, &key), first);
    click(&mut ws, 2);
    assert!(open_notes(&ws, &key).is_empty());
    assert!(heard(&ws).is_empty());
}

#[test]
fn open_notes_cover_no_card_and_not_each_other() {
    let (_dir, ws, key) = open("system-map", &format!("{NOTED} open_notes = true,"));
    let notes = open_notes(&ws, &key);
    assert_eq!(notes.len(), 2);
    // At least as high as two lines of small words.
    let boxes: Vec<[f32; 4]> = notes.iter().map(|[x, y, w]| [*x, *y, *w, 50.0]).collect();
    let apart = |a: &[f32; 4], b: &[f32; 4]| {
        a[0] + a[2] <= b[0] || b[0] + b[2] <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1]
    };
    assert!(apart(&boxes[0], &boxes[1]), "{boxes:?}");
    for card in self::boxes(&ws, &key, "system-map-card") {
        assert!(
            boxes.iter().all(|note| apart(note, &card)),
            "{boxes:?} {card:?}"
        );
    }
}

const HOURS: &str = r#"series = { { name = "A" }, { name = "B" } },
    buckets = (function()
      local out = {}
      for n = 1, 60 do out[n] = { values = { n % 5, 3 } } end
      return out
    end)(),
    labels = { { index = 30, text = "Noon" } },
    at = told.at,"#;

#[test]
fn nothing_plays_without_bars() {
    let (_dir, mut ws, key) = open("activity-timeline", "series = {}, buckets = {}");
    ws.take_outbox();
    ws.send(&key, &key, "play".into());
    tell(&mut ws, &key, &[("clock", "timeline-it".into())]);
    assert!(heard(&ws).is_empty() && ws.take_outbox().is_empty());
}

#[test]
fn the_playhead_is_dragged_and_plays_to_the_end() {
    let (_dir, mut ws, key) = open("activity-timeline", HOURS);
    let scrub = |phase: &str, value: f64| {
        vec![
            ("scrub", true.into()),
            ("phase", phase.into()),
            ("value", Data::Number(value)),
        ]
    };
    tell(&mut ws, &key, &scrub("down", 12.2));
    tell(&mut ws, &key, &scrub("move", 12.4));
    tell(&mut ws, &key, &scrub("move", 57.0));
    let at = |n| Data::map([("at", Data::Integer(n))]);
    assert_eq!(heard(&ws), [at(12), at(57)]);

    // It plays from there on the app's clock, and stops it at the end.
    ws.take_outbox();
    ws.send(&key, &key, "play".into());
    let timer = |what: &str| {
        let mut msg = vec![(what, "timeline-it".into())];
        if what == "start" {
            msg.push(("seconds", Data::Integer(60)));
        }
        Data::Map(
            msg.into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
        )
    };
    let clock = |ws: &mut Workspace| {
        ws.take_outbox()
            .into_iter()
            .map(|(provider, from, msg)| {
                assert!(provider.contains("clock") || from.contains("clock"));
                msg
            })
            .collect::<Vec<_>>()
    };
    let sent = |what| vec![timer(what)];
    assert_eq!(clock(&mut ws), sent("start"));
    for _ in 0..5 {
        tell(&mut ws, &key, &[
            ("clock", "timeline-it".into()),
            ("left", Data::Integer(50)),
        ]);
    }
    assert_eq!(heard(&ws)[2..], [at(57), at(59), at(60)]);
    assert_eq!(clock(&mut ws), sent("stop"));
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core maps_of_work -- --ignored --nocapture"]
fn a_pan_of_each_map() {
    for (name, props) in [
        ("cluster-map", groups(100)),
        ("system-map", PLACES.to_owned()),
        (
            "system-map",
            format!(
                "{PLACES} open_notes = true, notes = {{ {} }},",
                ["a", "e", "f", "h", "j", "m"]
                    .map(|id| format!(
                        r#"{{ id = "{id}", text = "Ten words or so about what is slow here." }},"#
                    ))
                    .concat()
            ),
        ),
        ("activity-timeline", HOURS.to_owned()),
    ] {
        let (_dir, mut ws, key) = open(name, &props);
        let mut times: Vec<f64> = (0..300)
            .map(|n| {
                let start = Instant::now();
                let msg = if name == "activity-timeline" {
                    vec![
                        ("scrub", true.into()),
                        ("phase", "move".into()),
                        ("value", Data::Integer(n % 60 + 1)),
                    ]
                } else {
                    vec![
                        ("wheel", true.into()),
                        ("x", Data::Number(0.5)),
                        ("y", Data::Number(0.5)),
                        (
                            "dx",
                            Data::Integer(if n % 2 == 0 {
                                3
                            } else {
                                -3
                            }),
                        ),
                        ("dy", Data::Integer(0)),
                    ]
                };
                tell(&mut ws, &key, &msg);
                start.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        times.sort_by(f64::total_cmp);
        eprintln!(
            "{name}: min {:.2} ms, median {:.2} ms",
            times[0], times[150]
        );
    }
}
