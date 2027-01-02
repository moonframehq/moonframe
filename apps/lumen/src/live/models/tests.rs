use {
    super::*,
    crate::{Preview, backend::Config, live::Event},
    ratatui::{Terminal, backend::TestBackend},
};

fn preview() -> Preview {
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
    chat.receive(
        Event::Models(Ok(vec!["alpha".into(), "beta".into(), "better".into()])),
        true,
    );
    Preview {
        live: Some(chat),
        ..Preview::default()
    }
}

#[test]
fn filter_paste_and_cancel_preserve_drafts_even_when_they_are_commands() {
    let mut app = preview();
    app.draft = "/quit".into();
    app.live.as_mut().unwrap().open_models("");
    assert!(!app.quit_command());
    assert!(app.edit(Some("BET")));
    assert!(app.edit(Some("\n")));
    assert_eq!(
        app.live
            .as_ref()
            .unwrap()
            .models
            .picker
            .as_ref()
            .unwrap()
            .query,
        "BET"
    );
    let chat = app.live.as_mut().unwrap();
    assert!(chat.models.filtered().eq(["beta", "better"]));
    chat.model_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
    assert_eq!(chat.models.current(), Some("alpha"));
    assert!(app.quit_command());
    assert_eq!(app.draft, "/quit");
}

#[test]
fn active_id_and_filter_are_visible_in_each_layout() {
    for theme in 0..crate::catalog::THEMES.len() {
        let mut app = preview();
        app.state.theme = theme;
        let chat = app.live.as_mut().unwrap();
        assert!(chat.submit(&mut "/model".into()));
        assert!(chat.is_empty());
        for width in [40, 100] {
            let mut term = Terminal::new(TestBackend::new(width, 13)).unwrap();
            let frame = term.draw(|f| crate::view::draw(f, &app)).unwrap();
            let text = frame
                .buffer
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>();
            for fragment in [
                "Choose a model",
                "✓ alpha",
                "beta",
                "Enter Apply",
                "Esc Close",
                "F5 Refresh",
            ] {
                assert!(text.contains(fragment), "{text}");
            }
        }
    }
}

#[test]
fn command_boundaries_and_exact_id_matches() {
    assert_eq!(model_query("Show /model"), None);
    assert_eq!(model_query("/models"), None);
    assert_eq!(model_query("/model.rs"), None);
    let mut app = preview();
    let chat = app.live.as_mut().unwrap();
    let mut draft = String::from(" /MODEL better ");
    assert!(chat.submit(&mut draft));
    assert!(draft.is_empty());
    chat.model_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(chat.models.current(), Some("better"));
    chat.open_models("");
    assert_eq!(chat.models.picker.as_ref().unwrap().selected, 2);
    assert!(chat.is_empty());
}

#[test]
fn refreshing_keeps_focus_by_id_without_changing_the_active_model() {
    let mut app = preview();
    let chat = app.live.as_mut().unwrap();
    chat.open_models("be");
    chat.model_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    chat.models.received(Ok(vec![
        "beta".into(),
        "alpha".into(),
        "below".into(),
        "better".into(),
    ]));
    assert_eq!(chat.models.current(), Some("alpha"));
    chat.model_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(chat.models.current(), Some("better"));
}

#[test]
fn removed_codex_model_requires_a_choice_and_keeps_the_draft() {
    let mut app = preview();
    let chat = app.live.as_mut().unwrap();
    chat.models = Models::new(None);
    chat.models
        .received(Ok(vec!["alpha".into(), "beta".into()]));
    assert_eq!(chat.models.current(), Some("alpha"));
    chat.open_models("");
    chat.models.received(Err("Temporary network failure"));
    assert_eq!(chat.models.current(), Some("alpha"));
    chat.models.received(Ok(Vec::new()));
    assert!(chat.models.needs_selection());
    chat.model_key(KeyCode::Esc.into());
    chat.models.received(Ok(vec!["beta".into()]));
    let mut draft = "my prompt".to_owned();
    assert!(chat.submit(&mut draft));
    assert_eq!(chat.models.current(), None);
    assert!(chat.models.picker.is_some());
    assert!(!chat.busy());
    chat.model_key(KeyCode::Enter.into());
    assert_eq!(chat.models.current(), Some("beta"));
    assert_eq!(draft, "my prompt");
}

#[test]
fn configured_api_model_can_be_absent_from_discovery() {
    let mut models = Models::new(Some("private".into()));
    models.received(Ok(vec!["public".into()]));
    assert_eq!(models.current(), Some("private"));
}
