use {
    super::*,
    crate::{
        Preview,
        backend::{Config, Update},
        live::{Chat, Event},
    },
    ratatui::{Terminal, backend::TestBackend},
};

const WIDE: (u16, u16) = (96, 30);

fn section(id: &str, rows: Value) -> Section {
    Section::parse(&json!({"id": id, "title": id, "rows": rows})).unwrap()
}

fn plan() -> Section {
    section(
        "Plan",
        json!([
            {"kind":"check","text":"Read","state":"done","detail":null,"done":null,"total":null},
            {"kind":"check","text":"Write","state":"doing"},
            {"kind":"check","text":"Test"}
        ]),
    )
}

fn long(id: &str) -> Section {
    section(
        id,
        (0..20)
            .map(|i| json!({"kind":"text","text":format!("{id} {i}")}))
            .collect(),
    )
}

fn app(size: (u16, u16)) -> Preview {
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    let mut chat = Chat::start(
        Config {
            base: "http://127.0.0.1:1/v1".into(),
            model: "alpha".into(),
            workspace: None,
            create: false,
        },
        tx,
    );
    chat.receive(Event::Ready, true);
    chat.resize(size.0, size.1);
    Preview {
        live: Some(chat),
        ..Preview::default()
    }
}

fn screen(app: &Preview, (width, height): (u16, u16)) -> Vec<String> {
    let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
    let frame = term.draw(|f| crate::view::draw(f, app)).unwrap();
    frame
        .buffer
        .content
        .chunks(width.into())
        .map(|row| row.iter().map(|cell| cell.symbol()).collect())
        .collect()
}

#[test]
fn headings_count_what_the_section_holds() {
    let side = |rows| match &section("s", rows).rows[0] {
        Row::Heading { side, .. } => side.clone(),
        row => panic!("{row:?}"),
    };
    assert!(matches!(&plan().rows[0], Row::Heading { side, .. } if side == "1 of 3"));
    assert_eq!(
        side(json!([{"kind":"progress","done":9,"total":8}])),
        "8 of 8"
    );
    assert_eq!(
        side(json!([{"kind":"item","text":"a"}, {"kind":"alert","text":"b"}])),
        "2"
    );
    assert_eq!(side(json!([{"kind":"text","text":"a"}])), "");
}

#[test]
fn content_is_cleaned_wrapped_and_bounded() {
    let text = format!(
        "one\n\x1b[31mtwo {} 界界界界界界界界界界界界界界",
        "x".repeat(60)
    );
    let parsed = section(
        &"long title ".repeat(9),
        json!([
            {"kind":"text","text":text},
            {"kind":"alert","text":text,"detail":text},
            {"kind":"field","text":text,"detail":text},
            {"kind":"text","text":"word ".repeat(9000)}
        ]),
    );
    let mut count = 0;
    for row in &parsed.rows {
        let (text, width) = match row {
            Row::Line { text, indent, .. } => (text.clone(), text.width() + usize::from(*indent)),
            Row::Heading { title, side } => (title.clone(), title.width() + side.width() + 1),
            row => panic!("{row:?}"),
        };
        assert!(width <= CELLS, "{text}");
        assert!(!text.contains(char::is_control));
        count += 1;
    }
    assert!(count < 60);
    assert_eq!(wrap("left it out, so there.", 12), [
        "left it out,",
        "so there."
    ]);
}

#[test]
fn mistakes_explain_themselves_to_the_model() {
    for (args, reason) in [
        (json!({"title":"x"}), "missing field `id`"),
        (json!({"id":" ","rows":[]}), "id is empty"),
        (json!({"id":"a","rows":[{"kind":"bar"}]}), "unknown variant"),
        (json!({"id":"a","rows":[{"kind":"text"}]}), "text"),
        (
            json!({"id":"a","rows":[{"kind":"progress","done":1,"total":0}]}),
            "above 0",
        ),
        (
            json!({"id":"a","rows":vec![json!({"kind":"text","text":"x"}); 25]}),
            "at most 24",
        ),
    ] {
        let err = Section::parse(&args).unwrap_err();
        assert!(err.contains(reason), "{err}");
    }
}

#[test]
fn sections_replace_in_place_and_redraw_only_for_visible_changes() {
    let mut pane = Pane::default();
    let gone = || section("Plan", json!([]));
    assert!(!pane.set(gone(), WIDE));
    assert!(pane.set(plan(), WIDE));
    assert!(pane.set(long("Notes"), WIDE));
    assert!(!pane.set(plan(), WIDE));
    assert!(pane.set(section("Plan", json!([{"kind":"text","text":"new"}])), WIDE));
    assert_eq!(pane.sections[0].id, "Plan");
    assert!(pane.toggle(WIDE));
    assert!(!pane.set(plan(), WIDE));
    assert!(!pane.set(gone(), WIDE));
    assert!(
        pane.set(section("Notes", json!([])), WIDE),
        "clears the F3 hint"
    );
    assert!(pane.set(plan(), WIDE), "shows the F3 hint");
    for i in 0..20 {
        pane.set(long(&i.to_string()), WIDE);
    }
    assert_eq!(pane.sections.len(), MAX_SECTIONS);
    assert_eq!(pane.sections.last().unwrap().id, "19");
}

#[test]
fn wide_terminals_reflow_the_chat_beside_the_pane() {
    for theme in 0..crate::catalog::THEMES.len() {
        let mut app = app(WIDE);
        app.state.theme = theme;
        let chat = app.live.as_mut().unwrap();
        let text = "#".repeat(200);
        chat.receive(Event::Update(Update::Delta { text }), true);
        assert!(!screen(&app, WIDE).concat().contains("F3"));
        let chat = app.live.as_mut().unwrap();
        assert!(chat.receive(Event::Update(Update::Panel(plan())), true));
        chat.receive(
            Event::Update(Update::Delta {
                text: "after".into(),
            }),
            true,
        );
        let rows = screen(&app, WIDE);
        assert!(rows[2].contains("Plan") && rows[2].contains("1 of 3"));
        assert!(rows.iter().any(|row| row.contains("F3  hide pane")));
        assert!(!rows.concat().contains("F3 pane"));
        assert!(rows.iter().any(|row| row.starts_with("  · after")));
        // Nothing from the chat may be cut off behind the pane.
        assert_eq!(rows.concat().matches('#').count(), 200);
        let chat = app.live.as_mut().unwrap();
        assert!(chat.toggle_pane());
        let rows = screen(&app, WIDE);
        assert!(rows[2].contains("F3 pane") && !rows.concat().contains("Plan"));
    }
}

#[test]
fn narrow_terminals_open_the_pane_above_the_composer() {
    for (width, height) in [(40, 13), (91, 24)] {
        for theme in 0..crate::catalog::THEMES.len() {
            let size = (width, height);
            let mut app = app(size);
            app.state.theme = theme;
            app.draft = "my draft".into();
            let chat = app.live.as_mut().unwrap();
            chat.receive(Event::Update(Update::Panel(long("a"))), true);
            let rows = screen(&app, size);
            assert!(rows[2].contains("F3 pane") && !rows.concat().contains("a 0"));
            let chat = app.live.as_mut().unwrap();
            assert!(!chat.navigate(KeyCode::Down));
            assert!(chat.toggle_pane());
            let rows = screen(&app, size);
            assert!(rows.concat().contains("a 0") && rows.concat().contains("↑↓ scroll"));
            assert!(rows[usize::from(height) - 4].contains("my draft"));
            let chat = app.live.as_mut().unwrap();
            while chat.navigate(KeyCode::Down) {}
            assert!(screen(&app, size).concat().contains("a 19"));
            let chat = app.live.as_mut().unwrap();
            chat.receive(Event::Update(Update::Panel(section("a", json!([])))), true);
            assert!(!screen(&app, size).concat().contains("F3"));
        }
    }
}

#[test]
fn resizing_keeps_the_pane_usable() {
    let mut app = app(WIDE);
    let chat = app.live.as_mut().unwrap();
    chat.receive(Event::Update(Update::Panel(long("a"))), true);
    for size in [
        (30, 5),
        (40, 13),
        (92, 13),
        (200, 60),
        (91, 13),
        (1, 1),
        WIDE,
    ] {
        for toggle in [false, true] {
            let chat = app.live.as_mut().unwrap();
            chat.resize(size.0, size.1);
            if toggle {
                chat.toggle_pane();
            }
            chat.navigate(KeyCode::Down);
            screen(&app, size);
        }
    }
}
