use {
    super::*,
    crate::{
        backend::{Config, Update},
        live::Event,
        pane::Section,
    },
    ratatui::{Terminal, backend::TestBackend},
};

fn app() -> Preview {
    connected().0
}

/// The worker takes requests for as long as the receiver lives.
fn connected() -> (Preview, std::sync::mpsc::Receiver<crate::Message>) {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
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
    chat.resize(96, 30);
    let app = Preview {
        live: Some(chat),
        ..Preview::default()
    };
    (app, rx)
}

fn names(app: &Preview) -> Vec<&'static str> {
    let choices = app.live.as_ref().unwrap().choices(&app.draft);
    choices.iter().map(|choice| choice.name).collect()
}

fn press(app: &mut Preview, code: KeyCode) -> Option<bool> {
    app.command_key(KeyEvent::new(code, KeyModifiers::NONE))
}

fn add_section(app: &mut Preview) {
    let rows = serde_json::json!({"id":"a","rows":[{"kind":"text","text":"PANEL"}]});
    let section = Section::parse(&rows).unwrap();
    let chat = app.live.as_mut().unwrap();
    chat.receive(Event::Update(Update::Panel(section)), true);
}

#[test]
fn rejected_paste_keeps_the_cursor_and_blocks_submission() {
    let mut app = app();
    let chat = app.live.as_mut().unwrap();
    let draft = &mut app.draft;
    let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL);
    chat.edit(draft, Some("one two 界"));
    chat.edit_key(draft, KeyCode::Left.into());
    chat.edit(draft, Some(&"a".repeat(65536)));
    assert!(!chat.submit(draft));
    assert_eq!(draft, "one two 界");
    assert_eq!(chat.cursor(draft), "one two ".len());
    chat.edit_key(draft, key('w'));
    assert!(chat.notice.is_none());
    assert_eq!(draft, "one 界");
    chat.edit_key(draft, KeyCode::Delete.into());
    assert_eq!(draft, "one ");
}

#[test]
fn reserved_commands_stay_local_even_when_pasted() {
    let mut app = app();
    for text in [
        "/login",
        "/LOGOUT ",
        "/theme unknown",
        "/pane",
        "/quit later",
    ] {
        let chat = app.live.as_mut().unwrap();
        chat.edit(&mut app.draft, Some(text));
        assert!(chat.submit(&mut app.draft));
        assert!(chat.notice.is_some());
        assert_eq!(app.draft, text);
        assert_eq!(press(&mut app, KeyCode::Esc), Some(true));
        assert!(app.draft.is_empty());
    }
}

#[test]
fn typing_filters_and_other_text_stays_a_message() {
    let mut app = app();
    assert!(names(&app).is_empty());
    app.edit(Some("/"));
    assert_eq!(
        names(&app),
        COMMANDS.iter().map(|c| c.name).collect::<Vec<_>>()
    );
    add_section(&mut app);
    assert!(names(&app).contains(&"/pane"));
    app.edit(Some("TH"));
    assert_eq!(names(&app), ["/theme"]);
    for text in [
        "/home/me",
        "/é",
        "/model gpt",
        "/theme x",
        "say /",
        "/quit now",
        "/\n",
    ] {
        app.fill(text.into());
        assert!(names(&app).is_empty(), "{text}");
        assert_eq!(press(&mut app, KeyCode::Enter), None);
        assert_eq!(app.draft, text);
    }
}

#[test]
fn keys_move_complete_close_and_reopen() {
    let mut app = app();
    app.edit(Some("/"));
    assert_eq!(press(&mut app, KeyCode::Up), Some(true));
    assert_eq!(app.command(), Some(Action::Quit));
    assert!(app.quit_command());
    press(&mut app, KeyCode::Down);
    assert_eq!(app.command(), Some(Action::Model));
    assert!(!app.quit_command());
    assert_eq!(press(&mut app, KeyCode::Esc), Some(true));
    assert!(names(&app).is_empty());
    assert_eq!(
        press(&mut app, KeyCode::Esc),
        None,
        "Esc stops the reply again"
    );
    assert!(app.draft.is_empty());
    app.edit(Some("/t"));
    assert_eq!(press(&mut app, KeyCode::Tab), Some(true));
    assert_eq!(app.draft, "/theme ");
    assert_eq!(names(&app).len(), THEMES.len());
}

#[test]
fn enter_runs_the_selected_command_and_clears_the_draft() {
    let mut app = app();
    app.edit(Some("/th"));
    press(&mut app, KeyCode::Enter);
    app.edit(Some("pa"));
    assert_eq!(press(&mut app, KeyCode::Enter), Some(true));
    assert_eq!(THEMES[app.state.theme].name, "Paper");
    assert!(app.layout_changed && app.draft.is_empty());
    add_section(&mut app);
    app.edit(Some("/p"));
    press(&mut app, KeyCode::Enter);
    assert!(app.live.as_ref().unwrap().pane_closed());
    app.edit(Some("/m"));
    press(&mut app, KeyCode::Enter);
    assert!(app.live.as_ref().unwrap().models.picker.is_some());
    assert!(app.draft.is_empty());
}

#[test]
fn the_menu_sits_above_the_composer_in_every_theme() {
    for (width, height) in [(40, 13), (62, 20), (96, 30)] {
        for theme in 0..THEMES.len() {
            let mut app = app();
            app.state.theme = theme;
            app.live.as_mut().unwrap().resize(width, height);
            add_section(&mut app);
            if width < 92 {
                app.live.as_mut().unwrap().toggle_pane();
            }
            app.edit(Some("/"));
            let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
            let frame = term.draw(|f| crate::view::draw(f, &app)).unwrap();
            let rows: Vec<String> = frame
                .buffer
                .content
                .chunks(width.into())
                .map(|row| row.iter().map(|cell| cell.symbol()).collect())
                .collect();
            let composer = usize::from(height) - 4;
            assert!(rows[composer].contains("› /▏"));
            for (i, name) in names(&app).iter().enumerate() {
                let row = &rows[composer - 1 - names(&app).len() + i];
                assert!(row.contains(name), "{row}");
                assert_eq!(row.contains('›'), i == 0);
            }
            // Beside the chat the pane stays. Over it, the menu comes first.
            assert_eq!(rows.concat().contains("PANEL"), width >= 92);
        }
    }
}

#[test]
fn report_takes_its_words_and_asks_the_agent_as_a_visible_message() {
    let (tx, _rx) = std::sync::mpsc::sync_channel(1);
    let (mut app, _worker) = connected();
    app.edit(Some("/report the menu\nflickers"));
    assert_eq!(press(&mut app, KeyCode::Enter), Some(true));
    assert!(app.draft.is_empty() && !app.animating());
    let report = app.report.as_ref().unwrap();
    assert_eq!(report.text, "the menu\nflickers");
    assert!(!report.can_ask, "an empty chat holds nothing to draft from");
    app.report = None;

    let chat = app.live.as_mut().unwrap();
    chat.receive(Event::Update(Update::Delta { text: "Hi".into() }), true);
    app.edit(Some("/rep"));
    press(&mut app, KeyCode::Enter);
    app.edit(Some("it flickers"));
    app.report_key(KeyCode::Up.into(), &tx).unwrap();
    app.report_key(KeyCode::Enter.into(), &tx).unwrap();
    assert!(app.report.is_none());
    let chat = app.live.as_ref().unwrap();
    assert!(chat.busy());
    assert!(
        chat.visible()
            .any(|(_, text, _)| text.contains("it flickers"))
    );
}

#[test]
fn a_draft_waits_for_the_user_and_opens_for_review() {
    let mut app = app();
    let args = serde_json::json!({"kind":"idea","text":" Add\ttabs\u{1b} "});
    let draft = crate::report::tool::parse(&args).unwrap();
    for bad in [
        serde_json::json!({"kind":"idea","text":" "}),
        serde_json::json!({"kind":"other","text":"x"}),
        serde_json::json!({"kind":"bug","text":"x".repeat(5000)}),
    ] {
        assert!(crate::report::tool::parse(&bad).is_err());
    }
    let chat = app.live.as_mut().unwrap();
    chat.receive(Event::Update(Update::Report(draft.clone())), true);
    assert!(
        chat.visible()
            .any(|(_, text, _)| text.contains("/report to review"))
    );
    assert!(app.report.is_none(), "it never opens on its own");
    app.report_draft = Some(draft);
    app.edit(Some("/report"));
    press(&mut app, KeyCode::Enter);
    let report = app.report.as_ref().unwrap();
    assert_eq!(report.review.as_ref().unwrap().text, "Add tabs");
    assert!(report.by_agent && app.report_draft.is_none());
}
