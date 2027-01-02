use {
    super::*,
    ratatui::{Terminal, backend::TestBackend},
};

fn press(app: &mut Preview, code: KeyCode) {
    app.key(KeyEvent::new(code, KeyModifiers::NONE));
}

#[test]
fn switch_billing_route_preserves_draft() {
    let mut app = Preview::default();
    app.edit(Some("remember this"));
    app.show(Some(Menu::Model));
    app.edit(Some("work"));
    app.choose();
    let route = &catalog::MODELS[app.model];
    assert_eq!(route.name, "GPT-5.4");
    assert_eq!(route.detail, "API key");
    assert_eq!(app.draft, "remember this");
    app.show(Some(Menu::Model));
    assert_eq!(app.selected, app.model);
}

#[test]
fn slash_search_inserts_a_skill_and_handles_empty_results() {
    let mut app = Preview::default();
    press(&mut app, KeyCode::Char('/'));
    app.edit(Some("skills"));
    app.choose();
    app.edit(Some("reviewx"));
    app.choose();
    assert_eq!(app.menu, Some(Menu::Skills));
    press(&mut app, KeyCode::Backspace);
    app.choose();
    assert_eq!(app.draft, "$review ");
    assert!(app.menu.is_none());
}

#[test]
fn login_and_approval_ignore_typed_input() {
    let mut app = Preview::default();
    app.show(Some(Menu::Login));
    app.selected = Menu::Login
        .entries()
        .iter()
        .position(|row| row.next == Some(Menu::Api))
        .unwrap();
    app.choose();
    assert_eq!(app.menu, Some(Menu::Api));
    app.edit(Some("ignored"));
    app.choose();
    assert!(app.login_step.is_some());
    press(&mut app, KeyCode::Char('a'));
    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.menu, Some(Menu::Login));
    app.show(Some(Menu::Approval));
    app.edit(Some("allow"));
    assert!(app.query.is_empty());
    app.choose();
    assert!(app.notice.starts_with("Denied"));
    assert!(app.draft.is_empty());
}

#[test]
fn editing_respects_graphemes_and_strips_control_characters() {
    let mut app = Preview::default();
    app.edit(Some("ab\x1b\n👩‍💻"));
    press(&mut app, KeyCode::Backspace);
    assert_eq!(app.draft, "ab");
}

#[test]
fn resize_all_menus_and_long_drafts() {
    let mut app = Preview::default();
    app.edit(Some(&"東京".repeat(100)));
    for theme in 0..catalog::THEMES.len() {
        app.state.theme = theme;
        for (width, height) in [(1, 1), (40, 13), (52, 20), (80, 24), (92, 30)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            app.show(None);
            terminal.draw(|f| view::draw(f, &app)).unwrap();
            let screens = catalog::COMMANDS.iter().filter_map(|item| item.next);
            for menu in screens.chain([Menu::Commands, Menu::Api]) {
                app.show(Some(menu));
                for (idx, item) in menu.entries().iter().enumerate() {
                    app.selected = idx;
                    let frame = terminal.draw(|f| view::draw(f, &app)).unwrap();
                    if width < 40 {
                        continue;
                    }
                    let text = frame
                        .buffer
                        .content
                        .iter()
                        .map(|cell| cell.symbol())
                        .collect::<String>();
                    assert!(text.contains(item.name), "{text}");
                }
            }
        }
    }
}

#[test]
fn preview_layout_then_cancel_or_apply() {
    let mut app = Preview::default();
    app.show(Some(Menu::Theme));
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Esc);
    assert_eq!(catalog::THEMES[app.state.theme].name, "Bare");
    app.show(Some(Menu::Theme));
    press(&mut app, KeyCode::Down);
    app.choose();
    assert_eq!(catalog::THEMES[app.state.theme].name, "Dusk");
    press(&mut app, KeyCode::F(2));
    assert_eq!(catalog::THEMES[app.state.theme].name, "Paper");
}

#[test]
fn compact_only_the_selected_session() {
    let mut app = Preview::default();
    app.show(Some(Menu::Compact));
    app.choose();
    assert_eq!(app.state.context(), 28);
    app.show(Some(Menu::Compact));
    press(&mut app, KeyCode::Down);
    app.choose();
    assert_eq!(app.state.context(), 10);
    app.show(Some(Menu::Resume));
    app.edit(Some("cache"));
    app.choose();
    assert_eq!(app.state.context(), 28);
    assert_eq!(
        panels::SESSIONS[app.state.session].name,
        "Cache invalidation"
    );
}

#[test]
fn toggles_are_visible_after_reopening() {
    let mut app = Preview::default();
    for (menu, status) in [
        (Menu::Permissions, "Deny"),
        (Menu::Mcp, "Offline"),
        (Menu::Jobs, "Stopped"),
    ] {
        app.show(Some(menu));
        app.choose();
        press(&mut app, KeyCode::Esc);
        app.show(Some(menu));
        assert_eq!(app.state.status(menu, 0, &menu.entries()[0]), status);
    }
}

#[test]
fn inline_file_and_skill_search_preserve_prompt() {
    let mut app = Preview::default();
    app.edit(Some("Read "));
    press(&mut app, KeyCode::Char('@'));
    app.edit(Some("cache"));
    app.choose();
    press(&mut app, KeyCode::Char('$'));
    app.edit(Some("review"));
    app.choose();
    assert_eq!(app.draft, "Read @src/cache.rs $review ");
}

#[test]
fn bare_expands_tools_and_keeps_billing_visible() {
    let mut app = Preview::default();
    app.state.theme = catalog::THEMES
        .iter()
        .position(|theme| theme.name == "Bare")
        .unwrap();
    let mut terminal = Terminal::new(TestBackend::new(40, 20)).unwrap();
    let mut render = |app: &Preview| {
        terminal
            .draw(|f| view::draw(f, app))
            .unwrap()
            .buffer
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>()
    };
    let collapsed = render(&app);
    assert!(collapsed.contains("Membership"));
    assert!(!collapsed.contains("cargo test search"));
    let key = KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL);
    app.key(key);
    assert!(render(&app).contains("cargo test search"));
    app.key(key);
    assert_eq!(render(&app), collapsed);
    app.show(Some(Menu::Commands));
    app.edit(Some("model"));
    app.choose();
    press(&mut app, KeyCode::Down);
    app.choose();
    assert!(render(&app).contains("OpenAI · Work · API key"));
}

#[test]
fn first_run_hint_is_nonblocking_and_late_settings_respect_input() {
    let mut app = Preview::default();
    assert!(app.restore_layout(None, false));
    assert!(app.first_run);
    press(&mut app, KeyCode::Char('x'));
    assert_eq!(app.draft, "x");
    assert!(!app.first_run);
    press(&mut app, KeyCode::F(2));
    let choice = app.state.theme;
    assert!(!app.restore_layout(Some(0), true));
    assert_eq!(app.state.theme, choice);
    assert_eq!(app.draft, "x");
}

#[test]
fn layout_name_round_trip() {
    let dir = std::env::temp_dir().join(format!("lm-layout-test-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let file = dir.join("layout");
    assert_eq!(preferences::load(&file).unwrap(), None);
    for (index, theme) in catalog::THEMES.iter().enumerate() {
        preferences::save(&file, index).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), theme.name);
        let mut next = Preview::default();
        next.restore_layout(preferences::load(&file).unwrap(), false);
        assert_eq!(next.state.theme, index);
        assert!(!next.first_run);
    }
    std::fs::write(&file, "unknown").unwrap();
    assert_eq!(preferences::load(&file).unwrap(), None);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

// Count actual draw requests from the event loop, including startup.
fn frames(app: &mut Preview, events: impl IntoIterator<Item = Event>) -> usize {
    let (tx, rx) = std::sync::mpsc::sync_channel(32);
    for event in events {
        tx.try_send(Message::Input(Ok(event))).unwrap();
    }
    tx.try_send(Message::Input(Ok(Event::Key(KeyEvent::new(
        KeyCode::Char('q'),
        KeyModifiers::CONTROL,
    )))))
    .unwrap();
    let mut count = 0;
    run(app, rx, tx, None, (92, 30), |_| {
        count += 1;
        Ok(())
    })
    .unwrap();
    count
}

#[test]
fn quit_commands_exit_before_the_next_key_in_the_picker_or_draft() {
    let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    for command in ["/quit", "/exit"] {
        let mut app = Preview::default();
        let typed = command.chars().map(|ch| key(KeyCode::Char(ch)));
        let submit = [key(KeyCode::Enter), key(KeyCode::F(2))];
        frames(&mut app, typed.chain(submit.clone()));
        assert!(!app.layout_changed);
        assert_eq!(app.matches().nth(app.selected).unwrap().1.name, command);

        let mut pasted = Preview::default();
        frames(
            &mut pasted,
            [Event::Paste(command.into())].into_iter().chain(submit),
        );
        assert!(!pasted.layout_changed);
    }
}

#[test]
fn quit_is_local_to_the_composer_and_command_picker() {
    let mut app = Preview::default();
    for draft in ["explain /quit", "/exit now", "/quitter", "/quit\nnext"] {
        app.draft = draft.into();
        assert!(!app.quit_command());
    }
    app.draft = "/exit".into();
    app.history.open = true;
    assert!(!app.quit_command());
    app.history.close();
    app.show(Some(Menu::Model));
    app.edit(Some("quit"));
    assert!(!app.quit_command());
    app.show(Some(Menu::Commands));
    app.edit(Some("no match"));
    assert!(!app.quit_command());
    app.show(Some(Menu::Commands));
    app.selected = catalog::COMMANDS
        .iter()
        .position(|c| c.name == "/exit")
        .unwrap();
    assert!(app.quit_command());
}

#[test]
fn every_layout_advertises_quit_in_the_composer_and_picker() {
    for (width, height) in [(40, 13), (68, 20), (80, 24), (92, 30)] {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        for theme in 0..catalog::THEMES.len() {
            let mut app = Preview::default();
            app.state.theme = theme;
            for menu in [None, Some(Menu::Commands)] {
                app.show(menu);
                if menu.is_some() {
                    app.edit(Some("quit"));
                }
                let frame = terminal.draw(|f| view::draw(f, &app)).unwrap();
                let text = frame
                    .buffer
                    .content
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<String>();
                assert!(text.contains("Ctrl+C"), "{text}");
                assert!(
                    text.contains("Ctrl+Q") || text.contains("Ctrl+C/Q"),
                    "{text}"
                );
                if menu.is_some() || width >= 68 {
                    assert!(text.contains("/quit"), "{text}");
                }
            }
        }
    }
}

#[test]
fn ignored_keys_do_not_request_frames() {
    use KeyCode::{Backspace, Down, Enter, Esc, Left, Right, Tab, Up};
    let mut app = Preview::default();
    let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    assert_eq!(
        frames(
            &mut app,
            [Left, Right, Up, Down, Tab, Backspace, Esc].map(key)
        ),
        1
    );
    app.first_run = true;
    assert_eq!(frames(&mut app, [Left, Left].map(key)), 2);
    assert!(!app.first_run);
    assert_eq!(frames(&mut app, [Enter, Enter].map(key)), 2);
    app.show(Some(Menu::Model));
    assert_eq!(frames(&mut app, [Up, Down, Up, Up].map(key)), 3);
    app.edit(Some("no such model"));
    assert_eq!(frames(&mut app, [Enter, Tab, Down, Up].map(key)), 1);
    app.show(Some(Menu::Jobs));
    assert_eq!(frames(&mut app, [Enter, Enter].map(key)), 2);
}

#[test]
fn pasted_picker_queries_filter_and_preserve_the_draft() {
    for (menu, query, expected) in [
        (Menu::Commands, "model", "/model"),
        (Menu::Model, "Work", "GPT-5.4"),
        (Menu::Files, "src/cache.rs", "src/cache.rs"),
        (Menu::Skills, "review", "review"),
        (Menu::Resume, "cache", "Cache invalidation"),
    ] {
        let mut app = Preview::default();
        app.edit(Some("draft"));
        app.show(Some(menu));
        press(&mut app, KeyCode::Down);
        assert_eq!(
            frames(&mut app, [Event::Paste(format!("\x1b{query}\n"))]),
            2
        );
        assert_eq!(app.query, query);
        assert_eq!(app.selected, 0);
        assert_eq!(app.matches().next().unwrap().1.name, expected);
        assert_eq!(app.draft, "draft");
    }
}

#[test]
fn ignored_pastes_leave_history_and_read_only_panels_untouched() {
    let mut app = Preview::default();
    let paste = || Event::Paste("ignored".into());
    app.show(Some(Menu::Login));
    app.choose();
    assert!(app.login_step.is_some());
    assert_eq!(frames(&mut app, [paste()]), 1);
    app.show(Some(Menu::Approval));
    assert_eq!(frames(&mut app, [paste()]), 1);
    app.show(None);
    app.history.open = true;
    assert_eq!(frames(&mut app, [paste()]), 1);
    assert!(app.draft.is_empty() && app.query.is_empty());
    app.history.close();
    assert_eq!(
        frames(&mut app, [Event::Paste("x".repeat(2100)), paste()]),
        2
    );
    assert_eq!(app.draft.len(), 2048);
}

#[cfg(feature = "headless")]
fn live_preview() -> Preview {
    let (tx, _) = std::sync::mpsc::sync_channel(1);
    Preview {
        live: Some(live::Chat::start(
            backend::Config {
                base: "http://127.0.0.1:1".into(),
                model: "local".into(),
                workspace: None,
                create: false,
            },
            tx,
        )),
        ..Default::default()
    }
}

#[cfg(feature = "headless")]
#[test]
fn live_exit_works_before_connecting_and_respects_paste_rejection() {
    let key = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    let mut app = live_preview();
    assert!(app.edit(Some("/exit")));
    assert!(app.edit(Some("\x1b")));
    assert!(!app.quit_command());
    assert!(app.edit(Some(" ")));
    assert!(app.quit_command());
    frames(&mut app, [key(KeyCode::Enter), key(KeyCode::F(2))]);
    assert!(!app.layout_changed);
}

#[cfg(feature = "headless")]
#[test]
fn live_paste_is_atomic_and_retains_whitespace() {
    let mut app = live_preview();
    let input = format!("first\nsecond\t{}\nkeep me", "x".repeat(2100));
    assert!(app.edit(Some(&input)));
    assert_eq!(app.draft, input);
    assert!(app.edit(Some(&"x".repeat(65536))));
    assert_eq!(app.draft, input);
    assert!(!app.edit(Some("")));
    assert!(app.live.as_ref().unwrap().notice.is_some());
    assert!(app.edit(None));
    assert!(app.live.as_ref().unwrap().notice.is_none());
}

#[test]
fn codex_panel_shows_the_full_ssh_url_before_requesting_a_code() {
    let mut app = Preview::default();
    press(&mut app, KeyCode::Char('/'));
    app.edit(Some("login"));
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Enter);
    assert!(app.codex_panel());
    for theme in 0..catalog::THEMES.len() {
        app.state.theme = theme;
        let mut terminal = Terminal::new(TestBackend::new(40, 13)).unwrap();
        terminal.draw(|frame| view::draw(frame, &app)).unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(text.contains(catalog::DEVICE_URL));
        #[cfg(feature = "headless")]
        {
            assert!(app.codex.is_none());
            assert!(text.contains("Enter sign in"));
        }
        #[cfg(not(feature = "headless"))]
        assert!(text.contains("--features headless"));
    }
    press(&mut app, KeyCode::Esc);
    assert!(!app.codex_panel());
}

#[test]
fn theme_arrows_follow_the_preview_even_on_narrow_terminals() {
    for width in [40, 59, 60, 108] {
        let mut terminal = Terminal::new(TestBackend::new(width, 13)).unwrap();
        let mut app = Preview::default();
        app.show(Some(Menu::Theme));
        for theme in catalog::THEMES {
            let frame = terminal.draw(|frame| view::draw(frame, &app)).unwrap();
            let row = |y| {
                (0..width)
                    .map(|x| frame.buffer[(x, y)].symbol())
                    .collect::<String>()
            };
            let choices = row(11);
            assert!(
                choices.contains(&format!("← {} →", theme.name)),
                "{choices}"
            );
            let keys = row(12);
            for hint in ["← Prev", "→ Next", "Enter Apply", "Esc Cancel"] {
                assert!(keys.contains(hint), "{keys}");
            }
            assert_eq!(app.state.theme, 0);
            press(&mut app, KeyCode::Right);
        }
        assert_eq!(app.selected, 0);
        press(&mut app, KeyCode::Left);
        assert_eq!(app.selected, catalog::THEMES.len() - 1);
        press(&mut app, KeyCode::Enter);
        assert_eq!(app.state.theme, catalog::THEMES.len() - 1);
    }
}

#[test]
fn theme_hint_teaches_navigation_once_without_replacing_the_draft() {
    for theme in 0..catalog::THEMES.len() {
        for width in [40, 100] {
            let mut terminal = Terminal::new(TestBackend::new(width, 26)).unwrap();
            let mut render = |app: &Preview| {
                terminal
                    .draw(|frame| view::draw(frame, app))
                    .unwrap()
                    .buffer
                    .content
                    .iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>()
            };
            let mut app = Preview::default();
            app.state.theme = theme;
            app.edit(Some("unsent draft"));
            app.show(Some(Menu::Theme));
            let hint = if width == 40 {
                "Press ← or →"
            } else {
                "left or right arrow key"
            };
            assert!(render(&app).contains(hint));
            press(&mut app, KeyCode::Esc);
            assert!(render(&app).contains("unsent draft"));
            app.show(Some(Menu::Theme));
            assert!(render(&app).contains(hint));
            press(&mut app, KeyCode::Left);
            assert!(render(&app).contains("unsent draft"));
            press(&mut app, KeyCode::Esc);
            app.show(Some(Menu::Theme));
            assert!(!render(&app).contains(hint));
            assert_eq!(app.state.theme, theme);
        }
    }
}

#[test]
fn modals_restore_the_backdrop_and_keep_focus_out_of_the_draft() {
    use ratatui::style::Modifier;
    for (index, theme) in catalog::THEMES.iter().enumerate() {
        let mut app = Preview::default();
        app.state.theme = index;
        app.edit(Some("draft 東京"));
        let mut terminal = Terminal::new(TestBackend::new(100, 28)).unwrap();
        let mut render = |app: &Preview| {
            terminal
                .draw(|f| view::draw(f, app))
                .unwrap()
                .buffer
                .clone()
        };
        let before = render(&app);
        app.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
        let overlay = render(&app);
        let modal = matches!(theme.name, "Dusk" | "Studio");
        assert_eq!(overlay[(0, 0)].modifier.contains(Modifier::DIM), modal);
        if modal {
            assert_eq!(overlay[(3, 1)].symbol(), before[(3, 1)].symbol());
            let symbols = overlay
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(symbols.contains("Search commands…"));
            assert_eq!(symbols.matches('▏').count(), 1);
        }
        app.edit(Some("no such command"));
        let filtered = render(&app);
        assert!(
            filtered
                .content
                .iter()
                .map(|c| c.symbol())
                .collect::<String>()
                .contains("No matches")
        );
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.draft, "draft 東京");
        assert_eq!(render(&app), before);
    }
}

#[test]
fn searchable_shortcuts_open_the_requested_menu_and_preserve_the_draft() {
    let mut app = Preview::default();
    app.edit(Some("read this"));
    press(&mut app, KeyCode::F(1));
    app.edit(Some("ctrl k"));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.menu, Some(Menu::Model));
    assert!(app.query.is_empty());
    press(&mut app, KeyCode::Esc);
    assert_eq!(app.draft, "read this");
    app.show(Some(Menu::Commands));
    app.edit(Some("shortcuts"));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.menu, Some(Menu::Shortcuts));
    app.edit(Some("quit"));
    assert!(!app.quit_command());
}
