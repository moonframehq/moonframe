//! What the export draws.

use {
    super::*,
    crate::{
        layout::{Approx, Measure as _, Options, layout},
        parse,
    },
};

#[test]
fn a_diagram_exports_as_svg_with_every_part() {
    let d = parse::mermaid::parse(
        "flowchart LR\n a[\"A & B\"] -->|go| b{B?}\n b -.-> c[(C)]\n subgraph g [Group]\n c\n end",
    )
    .unwrap();
    let out = layout(&d, &Approx, &Options::default(), None);
    let svg = drawn(&d, &out, &Colors::dark(), "Inter", &["b".into()]);
    assert!(svg.starts_with("<svg ") && svg.ends_with("</svg>"));
    assert!(svg.contains("A &amp; B"), "{svg}");
    assert!(svg.contains("<polygon"), "a diamond and an arrowhead");
    assert!(svg.contains("stroke-dasharray=\"6 4\""), "the dashed edge");
    assert!(svg.contains(">go<"), "the edge label");
    assert!(svg.contains(&Colors::dark().accent), "the highlight");
    assert!(svg.contains(">Group<"));
}

#[test]
fn no_text_or_color_writes_markup_into_the_svg() {
    let mut d = parse::mermaid::parse("flowchart LR\n a --> b").unwrap();
    d.nodes[0].fill = Some("#\" onload=\"alert(1)".into());
    d.nodes[1].label = "<script>".into();
    let out = layout(&d, &Approx, &Options::default(), None);
    let svg = drawn(&d, &out, &Colors::light(), "\"><script>", &[]);
    assert!(
        !svg.contains("\" onload") && !svg.contains("<script"),
        "{svg}"
    );
}

#[test]
fn a_long_message_to_itself_fits_in_the_export() {
    let d = parse::mermaid::parse(
        "sequenceDiagram\n A->>A: a very long message that the actor sends to itself to check",
    )
    .unwrap();
    let out = layout(&d, &Approx, &Options::default(), None);
    let label = out.messages[0].label.unwrap();
    let svg = svg_of(&d, &out, &Colors::light());
    let width: f32 = svg
        .split("width=\"")
        .nth(1)
        .and_then(|w| w.split('"').next())
        .unwrap()
        .parse()
        .unwrap();
    let shift = MARGIN - bounds(&d, &out).x;
    let right = label.x + shift + Approx.width(&d.messages[0].label, SMALL) / 2.0;
    assert!(right <= width, "label ends at {right}, canvas {width}");
}

#[test]
fn a_border_is_inside_its_box_and_a_faded_one_over_the_whole_fill() {
    let mut d = parse::mermaid::parse("flowchart LR\n a --> b").unwrap();
    d.nodes[0].at = Some(Rect::new(0.0, 0.0, 100.0, 40.0));
    d.nodes[1].at = Some(Rect::new(200.0, 0.0, 100.0, 40.0));
    d.nodes[1].tone = Some(Tone::Accent);
    let out = layout(&d, &Approx, &Options::default(), None);
    let svg = svg_of(&d, &out, &Colors::light());
    let solid = r##"<rect x="24.50" y="24.50" width="99.00" height="39.00" rx="3.50" fill="#ffffff" stroke="#112233""##;
    assert!(svg.contains(solid), "{svg}");
    let under =
        r##"<rect x="224.00" y="24.00" width="100.00" height="40.00" rx="4.00" fill="#ffffff"/>"##;
    assert!(svg.contains(under), "{svg}");
    assert!(svg.contains(r#"stroke-opacity="0.800""#), "{svg}");
}

#[test]
fn a_note_has_its_folded_corner_and_text_is_set_as_measured() {
    let mut d = parse::mermaid::parse("flowchart LR\n a[Memo]").unwrap();
    d.nodes[0].kind = NodeKind::Note;
    d.nodes[0].at = Some(Rect::new(0.0, 0.0, 120.0, 60.0));
    let out = layout(&d, &Approx, &Options::default(), None);
    let svg = svg_of(&d, &out, &Colors::light());
    let fold = r##"<polygon points="130.00,24.00 144.00,38.00 130.00,38.00" fill="#112233" fill-opacity="0.500"/>"##;
    assert!(svg.contains(fold), "{svg}");
    let line = approx("Memo", FONT, true);
    let middle = 24.0 + 10.0 + FONT * label::LINE / 2.0;
    assert!(
        svg.contains(&format!("y=\"{:.2}\"", middle + line.rise)),
        "{svg}"
    );
    assert!(
        svg.contains(&format!("textLength=\"{:.2}\"", line.width)),
        "{svg}"
    );
}

#[test]
fn the_line_of_a_hollow_head_stops_short_of_it() {
    let d = parse::mermaid::parse("classDiagram\n Animal <|-- Duck").unwrap();
    let out = layout(&d, &Approx, &Options::default(), None);
    let svg = svg_of(&d, &out, &Colors::dark());
    // The line ends a head's length short of its tip.
    let route = out.edges.values().next().unwrap();
    let tip = route.points[0];
    let path = svg.split("<path d=\"M").nth(1).unwrap();
    let xy: Vec<f32> = path
        .split(' ')
        .next()
        .unwrap()
        .split(',')
        .map(|v| v.parse().unwrap())
        .collect();
    let shift = MARGIN - bounds(&d, &out).x;
    let shift_y = MARGIN - bounds(&d, &out).y;
    let gap = Point::new(xy[0], xy[1]).distance(Point::new(tip.x + shift, tip.y + shift_y));
    assert!(gap > 5.0, "the line stops short of the triangle: {gap}");
}

#[test]
fn a_participant_named_only_in_a_message_has_its_header() {
    let mut d = parse::mermaid::parse("sequenceDiagram\n Alice->>Bob: hi").unwrap();
    d.nodes.clear();
    let out = layout(&d, &Approx, &Options::default(), None);
    let svg = svg_of(&d, &out, &Colors::light());
    assert!(svg.contains(">Alice<") && svg.contains(">Bob<"), "{svg}");
}

#[test]
fn a_long_group_title_is_cut_to_its_group() {
    let mut d = parse::mermaid::parse("flowchart LR\n subgraph g [x]\n a\n end").unwrap();
    d.groups[0].label = "a group title far longer than the group it names".into();
    let out = layout(&d, &Approx, &Options::default(), None);
    let room = out.groups["g"].w - 20.0;
    let svg = svg_of(&d, &out, &Colors::light());
    let title = svg
        .split("font-size=\"11.20\"")
        .nth(1)
        .and_then(|t| t.split('>').nth(1))
        .and_then(|t| t.split('<').next())
        .unwrap();
    assert!(
        title.ends_with('…') && Approx.width(title, 11.2) <= room,
        "{title}"
    );
}

fn svg_of(d: &Diagram, out: &Layout, colors: &Colors) -> String {
    drawn(d, out, colors, "Inter", &[])
}

fn drawn(d: &Diagram, out: &Layout, colors: &Colors, font: &str, lit: &[String]) -> String {
    svg(d, out, colors, lit, &mut Pen {
        font,
        node: &node,
        measure: &mut approx,
    })
}

fn bounds(d: &Diagram, out: &Layout) -> Rect {
    drawn_bounds(d, out, &mut Pen {
        font: "Inter",
        node: &node,
        measure: &mut approx,
    })
}

/// Stands in for the view: a tone's outline shows what is under it.
fn node(kind: NodeKind, tone: Option<Tone>, fill: Option<&str>) -> NodeColors {
    NodeColors {
        fill: Paint::solid(fill.unwrap_or(if kind == NodeKind::Note {
            "#ffee00"
        } else {
            "#ffffff"
        })),
        outline: Paint::faded(
            "#112233",
            if tone.is_some() {
                0.8
            } else {
                1.0
            },
        ),
        text: Paint::solid("#445566"),
    }
}

fn approx(text: &str, size: f32, _: bool) -> Line {
    Line {
        width: Approx.width(text, size),
        rise: size * 0.35,
    }
}

#[test]
fn a_plain_text_node_keeps_its_whole_label() {
    let d =
        parse::dot::parse("digraph { a [shape=plaintext, label=\"Plain text label\"] }").unwrap();
    assert_eq!(d.nodes[0].kind, NodeKind::Text);
    let out = layout(&d, &Approx, &Options::default(), None);
    let svg = svg_of(&d, &out, &Colors::light());
    assert!(svg.contains(">Plain text label<"), "{svg}");
    assert!(!svg.contains('…'), "{svg}");
}

#[test]
fn a_long_label_wraps_inside_its_box_and_a_longer_one_is_cut() {
    let mut d = parse::mermaid::parse("flowchart LR\n a[x] --> b[y]").unwrap();
    d.nodes[0].label = "one two three four five six".into();
    d.nodes[0].at = Some(Rect::new(0.0, 0.0, 120.0, 80.0));
    d.nodes[1].label = "word ".repeat(40);
    d.nodes[1].at = Some(Rect::new(200.0, 0.0, 120.0, 60.0));
    let out = layout(&d, &Approx, &Options::default(), None);
    let svg = svg_of(&d, &out, &Colors::light());
    let lines: Vec<(&str, f32)> = svg
        .split("<text ")
        .skip(1)
        .map(|t| {
            let size = t.split("font-size=\"").nth(1).unwrap();
            let size = size.split('"').next().unwrap().parse().unwrap();
            let words = t.split('>').nth(1).unwrap();
            (words.trim_end_matches("</text"), size)
        })
        .collect();
    assert!(lines.len() > 3, "wrapped onto lines: {lines:?}");
    for (line, size) in &lines {
        assert!(Approx.width(line, *size) <= 108.0 + 0.01, "{line:?} fits");
    }
    assert!(lines.iter().any(|(l, _)| l.ends_with('…')), "{lines:?}");
}

#[test]
fn boxes_and_lines_of_text_sit_on_the_screens_pixels() {
    for (at, on) in [
        (3.1, 3.0),
        (3.25, 3.0),
        (3.3, 3.5),
        (-3.3, -3.5),
        (0.0, 0.0),
    ] {
        assert_eq!(snap(at), on, "{at}");
    }
}

#[test]
fn a_groups_dashes_go_round_it_a_whole_number_of_times() {
    let mut svg = String::new();
    let r = Rect::new(10.0, 20.0, 100.0, 60.0);
    dashes(&mut svg, r, 10.0, &Paint::solid("#112233"));
    let read = |name: &str| -> Vec<Vec<f32>> {
        svg.split(&format!("{name}=\""))
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap())
            .map(|value| value.split(' ').map(|n| n.parse().unwrap()).collect())
            .collect()
    };
    let (arrays, offsets) = (read("stroke-dasharray"), read("stroke-dashoffset"));
    // Four sides and four corners, the first from the start of a dash.
    assert_eq!((arrays.len(), offsets[0][0]), (8, 0.0));
    let period = arrays[0][0] + arrays[0][1];
    let corner = 10.0 * std::f32::consts::FRAC_PI_2;
    let around = 2.0 * (80.0 + 40.0) + 4.0 * corner;
    let times = around / period;
    assert!((times - times.round()).abs() < 0.05, "{times}");
    // The last corner leaves off where the first side starts.
    let left = (offsets[7][0] / 0.95 + corner) / period;
    assert!((left - left.round()).abs() < 0.01, "{left}");
}

#[test]
fn a_cylinders_lid_is_whole_over_its_body() {
    let mut svg = String::new();
    let (fill, outline) = (Paint::solid("#ffffff"), Paint::faded("#112233", 0.8));
    let r = Rect::new(0.0, 0.0, 100.0, 60.0);
    shape(&mut svg, NodeKind::Cylinder, r, &fill, &outline, 1.0);
    assert!(svg.contains(r#"<ellipse cx="50.00" cy="10.80""#), "{svg}");
}
