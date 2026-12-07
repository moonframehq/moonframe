//! What resolving an element's style costs, the work every element does
//! every frame: with the starter's stylesheet, and with `.a:hover .b`
//! rules added, to compare a change to `Stylesheet::resolve_in` before and
//! after on one machine.

use {super::*, std::fs};

/// Elements as a window has them, each with its classes.
const LOOKS: &[(Part, &[&str])] = &[
    (Part::Row, &["card", "speaker"]),
    (Part::Text, &["muted"]),
    (Part::Column, &[]),
    (Part::Button, &["ghost"]),
    (Part::Icon, &["pencil"]),
    (Part::Item, &["tab"]),
];

/// Nanoseconds to resolve one element, the median of nine runs.
fn per_element(style: &str) -> f64 {
    let dir = app(&[]);
    write(dir.path(), "style.luau", style);
    let workspace = Workspace::open(dir.path(), false);
    assert!(
        workspace.style_error().is_none(),
        "{:?}",
        workspace.style_error()
    );
    let sheet = workspace.stylesheet();
    let local = Rules::default();
    let looks: Vec<(Part, crate::Look)> = LOOKS
        .iter()
        .map(|(part, class)| {
            (*part, crate::Look {
                class: class.iter().map(|name| (*name).to_owned()).collect(),
                ..crate::Look::default()
            })
        })
        .collect();
    const ROUNDS: usize = 50_000;
    let mut runs: Vec<f64> = (0..9)
        .map(|_| {
            let start = std::time::Instant::now();
            for _ in 0..ROUNDS {
                for (part, look) in &looks {
                    std::hint::black_box(sheet.resolve(*part, look, false, &local));
                }
            }
            start.elapsed().as_secs_f64() * 1e9 / (ROUNDS * looks.len()) as f64
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[runs.len() / 2]
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-core style_resolve_cost -- --ignored --nocapture"]
fn style_resolve_cost() {
    let starter = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../app/style.luau"))
        .expect("the starter's stylesheet");
    println!(
        "starter stylesheet: {:.1} ns/element",
        per_element(&starter)
    );
    // The same, with a hovered ancestor's rules for two of the elements.
    let hovered = starter.replacen(
        "rules = {",
        "rules = {\n    [\".pencil\"] = { opacity = 0 },\n    [\".speaker:hover .pencil\"] = { opacity = 1 },\n    [\"row:hover .muted\"] = { color = \"accent\" },",
        1,
    );
    assert_ne!(
        hovered, starter,
        "the starter's stylesheet has a `rules` table"
    );
    println!(
        "with hovered-ancestor rules: {:.1} ns/element",
        per_element(&hovered)
    );

    // Many hovered-ancestor rules on one inner selector across two layers:
    // doubling rule count should scale near-linearly, not quadratically.
    for count in [250usize, 1_000, 4_000] {
        let mut local = Rules::default();
        let mut sheet = crate::Stylesheet::default();
        let style = crate::Style {
            opacity: Some(1.0),
            ..crate::Style::default()
        };
        for index in 0..count {
            let key: crate::style::Key = format!(".a{index}:hover .pencil").parse().unwrap();
            local.insert(key, style.clone());
            let key: crate::style::Key = format!(".a{index}:hover .pencil").parse().unwrap();
            sheet.rules.insert(key, style.clone());
        }
        let look = crate::Look {
            class: vec!["pencil".to_owned()],
            ..crate::Look::default()
        };
        let rounds = 200;
        let mut runs: Vec<f64> = (0..9)
            .map(|_| {
                let start = std::time::Instant::now();
                for _ in 0..rounds {
                    std::hint::black_box(sheet.resolve(Part::Icon, &look, false, &local));
                }
                start.elapsed().as_secs_f64() * 1e6 / rounds as f64
            })
            .collect();
        runs.sort_by(f64::total_cmp);
        println!(
            "layered {count} hovered-ancestor rules: {:.1} us/element",
            runs[runs.len() / 2]
        );
    }
}
