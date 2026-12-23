//! A view as an icon: what `Miniature::of` keeps of it.

use {
    super::app,
    crate::{Card, Ink, Miniature, Piece, Workspace},
};

fn of(body: &str) -> Option<Miniature> {
    let source = format!("return mod {{ view = function() return {body} end }}");
    let dir = app(&[("plugin", &source)]);
    let workspace = Workspace::open(dir.path(), false);
    let slot = workspace.slot("plugin").unwrap();
    assert!(slot.error().is_none(), "{:?}", slot.error());
    assert!(slot.broken().is_empty(), "{:?}", slot.broken());
    Miniature::of(&workspace, "plugin")
}

fn ink(text: &str) -> Ink {
    Ink::try_from(text.to_owned()).unwrap()
}

#[test]
fn a_status_item_is_its_icon_and_reading() {
    let clock = of(r#"ui.row { ui.icon "clock", ui.text "14:22" }"#).unwrap();
    assert_eq!(
        clock,
        Miniature::Mark(vec![
            Piece::Icon {
                name: "clock".into(),
                ink: ink("foreground")
            },
            Piece::Word {
                text: "14:22".into(),
                ink: ink("foreground")
            },
        ])
    );
    // A meter says more than the number beside it.
    let disk = of(r#"ui.row { ui.icon "hard-drive",
        ui.row { width = 80, height = 6, style = { background = "muted" },
            ui.row { width = 60, height = 6, style = { background = "success" } } },
        ui.text { "75%", tone = "muted" } }"#)
    .unwrap();
    let Miniature::Mark(pieces) = disk else {
        panic!("{disk:?}");
    };
    assert_eq!(pieces[1], Piece::Meter {
        full: 0.75,
        ink: ink("success")
    });
}

#[test]
fn a_sidebar_is_its_first_lines_with_the_selected_one_marked() {
    let rows = r#"ui.column { style = { background = "sidebar" },
        ui.text "Today",
        ui.row { style = { background = "accent/16" }, ui.icon "check",
            ui.column { ui.text "Fix the login test", ui.text "Done" } },
        ui.row { ui.text "Release notes" },
        ui.row { ui.text "Four" }, ui.row { ui.text "Five" }, ui.row { ui.text "Six" } }"#;
    let Some(Miniature::Page(cards)) = of(rows) else {
        panic!("not a page");
    };
    let inks: Vec<Option<Ink>> = cards.iter().map(|card| card.ink).collect();
    assert_eq!(inks, [None, Some(ink("accent/16")), None, None, None]);
    // Of the two lines beside the icon, the first.
    assert_eq!(cards[1].lines[0].len(), 2);
}

#[test]
fn notes_keep_their_colors_and_lines() {
    let notes = r##"ui.column {
        ui.column { style = { background = "#fde68a" }, ui.text "Ask Sam", ui.text "Today" },
        ui.column { style = { background = "#bfdbfe" }, ui.text "Ship on Thursday" } }"##;
    let Some(Miniature::Page(cards)) = of(notes) else {
        panic!("not a page");
    };
    let shape: Vec<_> = cards
        .iter()
        .map(|card| (card.ink, card.lines.len()))
        .collect();
    assert_eq!(shape, [
        (Some(ink("#fde68a")), 2),
        (Some(ink("#bfdbfe")), 1)
    ]);
}

#[test]
fn a_view_that_draws_nothing_has_none() {
    assert_eq!(of("ui.row {}"), None);
    assert_eq!(of("ui.column { ui.spacer(), ui.text '' }"), None);
}

#[test]
fn an_ink_reads_back_as_written() {
    for text in [
        "accent/16",
        "muted-foreground",
        "#fde68aff",
        "#000000ff #ffffffff/40",
    ] {
        assert_eq!(String::from(ink(text)), text);
    }
    for text in ["plaid", "#12", "accent/200", "#ééé", "url(x)"] {
        assert!(Ink::try_from(text.to_owned()).is_err(), "{text}");
    }
}

#[test]
fn a_published_one_is_checked() {
    let word = |text: &str| {
        Miniature::Mark(vec![Piece::Word {
            text: text.into(),
            ink: ink("accent"),
        }])
    };
    assert!(word("68%").sound());
    assert!(!word("far too long").sound());
    assert!(!word("a\u{202e}b").sound());
    let icon = |name: &str| {
        Miniature::Mark(vec![Piece::Icon {
            name: name.into(),
            ink: ink("accent"),
        }])
    };
    assert!(icon("clock").sound());
    assert!(!icon("../clock").sound());
    let line = vec![Piece::Dot { ink: ink("accent") }];
    let page = |lines| {
        Miniature::Page(vec![Card {
            ink: None,
            lines: vec![line.clone(); lines],
        }])
    };
    assert!(page(5).sound());
    assert!(!page(6).sound());
    assert!(!page(0).sound());
}
