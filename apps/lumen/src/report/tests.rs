use {
    super::*,
    ratatui::{Terminal, backend::TestBackend},
    std::{collections::BTreeMap, sync::mpsc},
};

const BUG: &str = include_str!("../../../../.github/ISSUE_TEMPLATE/bug_report.yml");
const IDEA: &str = include_str!("../../../../.github/ISSUE_TEMPLATE/feature_request.yml");

fn press(report: &mut Report, code: KeyCode) -> Step {
    report.key(code.into(), || "Linux x86_64 · Bare theme".into())
}

fn report(text: &str, browser: bool) -> Report {
    let mut report = Report::new(text);
    report.browser = browser;
    report
}

fn decode(text: &str) -> String {
    let mut bytes = vec![];
    let mut rest = text.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        if first != b'%' {
            bytes.push(first);
            rest = tail;
            continue;
        }
        let hex = std::str::from_utf8(&tail[..2]).unwrap();
        bytes.push(u8::from_str_radix(hex, 16).unwrap());
        rest = &tail[2..];
    }
    String::from_utf8(bytes).unwrap()
}

fn fields(link: &str) -> BTreeMap<String, String> {
    let (address, query) = link.split_once('?').unwrap();
    assert_eq!(
        address,
        "https://github.com/moonframehq/moonframe/issues/new"
    );
    query
        .split('&')
        .map(|pair| pair.split_once('=').unwrap())
        .map(|(name, value)| (name.to_owned(), decode(value)))
        .collect()
}

fn screen(app: &Preview, width: u16, height: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
    let frame = term.draw(|f| crate::view::draw(f, app)).unwrap();
    frame
        .buffer
        .content
        .chunks(width.into())
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>() + "\n")
        .collect()
}

#[test]
fn only_the_command_itself_opens_a_report() {
    assert_eq!(command("/report"), Some(""));
    assert_eq!(
        command("/Report  it broke\nbadly "),
        Some("it broke\nbadly")
    );
    for text in ["/reports", "/reporting x", "report", "see /report"] {
        assert_eq!(command(text), None, "{text}");
    }
}

#[test]
fn the_links_fill_in_the_forms_of_the_repository() {
    let words = "It broke & won't start: 100% “é”\n+1 #2";
    for (kind, form, own) in [
        (Kind::Bug, BUG, &["app", "system", "version", "what"][..]),
        (Kind::Idea, IDEA, &["app", "idea"][..]),
    ] {
        let review = Review::new(kind, words, "Linux · 96×30".into());
        let mut given = fields(&review.link);
        let template = given.remove("template").unwrap();
        assert!(matches!(
            (kind, template.as_str()),
            (Kind::Bug, "bug_report.yml") | (Kind::Idea, "feature_request.yml")
        ));
        // Nothing else is shared, and the form has a place for all of it.
        assert_eq!(given.keys().collect::<Vec<_>>(), own);
        for id in own {
            assert!(form.contains(&format!("\n    id: {id}\n")), "no field {id}");
        }
        assert!(form.contains(&format!("\n        - {}\n", given["app"])));
        let text = if kind == Kind::Bug {
            &given["what"]
        } else {
            &given["idea"]
        };
        assert_eq!(text, words);
        assert!(!review.cut);
    }
}

#[test]
fn a_long_report_is_cut_between_characters_and_says_so() {
    let mut report = report(&"👩‍💻日本".repeat(2000), true);
    press(&mut report, KeyCode::Enter);
    let review = report.review.as_ref().unwrap();
    assert!(review.cut && review.link.len() <= LONGEST && review.link.len() > LONGEST - 100);
    assert_eq!(fields(&review.link)["what"], review.text);
    let whole = ["👩‍💻", "日", "本"];
    assert!(whole.iter().any(|glyph| review.text.ends_with(glyph)));
    let app = Preview {
        report: Some(report),
        ..Preview::default()
    };
    assert!(screen(&app, 80, 24).contains("the end is cut"));
}

#[test]
fn control_codes_are_dropped_and_line_breaks_kept() {
    let mut report = report("a\x1b[31m\r\nb\tc", true);
    assert_eq!(report.text, "a[31m\nb c");
    assert!(!report.edit(Some("\x07")));
    press(&mut report, KeyCode::Backspace);
    assert!(report.text.ends_with("b "));
    report.key(
        KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
        String::new,
    );
    assert!(report.text.is_empty());
}

#[test]
fn enter_opens_a_browser_or_shows_the_link() {
    let mut local = report("x", true);
    assert_eq!(press(&mut local, KeyCode::Tab), Step::Draw);
    assert_eq!(local.kind, Kind::Idea);
    assert_eq!(press(&mut local, KeyCode::Enter), Step::Draw);
    assert_eq!(press(&mut local, KeyCode::Char('x')), Step::Ignore);
    assert_eq!(press(&mut local, KeyCode::Enter), Step::Open);
    assert_eq!(press(&mut local, KeyCode::Enter), Step::Ignore, "one tab");
    assert!(local.failed());
    assert!(!local.failed());
    assert_eq!(press(&mut local, KeyCode::Enter), Step::Draw);
    assert!(local.review.as_ref().unwrap().show_link);

    let mut remote = report("x", false);
    press(&mut remote, KeyCode::Enter);
    assert!(!remote.failed(), "a late failure of an earlier report");
    assert_eq!(press(&mut remote, KeyCode::Enter), Step::Draw);
    assert_eq!(press(&mut remote, KeyCode::Char('c')), Step::Copy);
    assert_eq!(press(&mut remote, KeyCode::Esc), Step::Draw);
    assert_eq!(press(&mut remote, KeyCode::Esc), Step::Close);
}

#[test]
fn closing_keeps_the_words_until_they_are_sent() {
    let (tx, _rx) = mpsc::sync_channel(1);
    let mut app = Preview::default();
    let key = |app: &mut Preview, code: KeyCode| app.report_key(code.into(), &tx).unwrap();
    assert_eq!(key(&mut app, KeyCode::Esc), None);
    app.open_report("");
    assert_eq!(key(&mut app, KeyCode::Esc), Some(true));
    assert_eq!(app.report_draft, None);
    app.open_report("it broke");
    key(&mut app, KeyCode::Down);
    key(&mut app, KeyCode::Esc);
    assert!(app.report.is_none());
    app.open_report("");
    let report = app.report.as_ref().unwrap();
    assert_eq!(
        (report.kind, report.text.as_str()),
        (Kind::Idea, "it broke")
    );
    assert!(report.review.is_none());
}

#[test]
fn the_preview_menu_takes_words_after_the_command() {
    let mut app = Preview::default();
    for ch in "/report The menu flickers".chars() {
        app.key(KeyCode::Char(ch).into());
    }
    assert!(screen(&app, 80, 24).contains("/report"));
    app.key(KeyCode::Enter.into());
    assert!(app.menu.is_none() && app.draft.is_empty());
    assert_eq!(app.report.as_ref().unwrap().text, "The menu flickers");
    assert!(!app.quit_command());
}

#[test]
fn every_page_fits_every_theme_and_size() {
    for theme in 0..THEMES.len() {
        for (width, height) in [(40, 13), (62, 20), (120, 40)] {
            let mut app = Preview::default();
            app.state.theme = theme;
            app.report = Some(report("The menu flickers", false));
            let report = app.report.as_mut().unwrap();
            report.can_ask = true;
            let page = screen(&app, width, height);
            for text in ["The menu flickers▏", "Lumen drafts from chat", "Esc Close"] {
                assert!(page.contains(text), "{page}");
            }
            press(app.report.as_mut().unwrap(), KeyCode::Enter);
            let page = screen(&app, width, height);
            for text in [
                env!("CARGO_PKG_VERSION"),
                "Linux x86_64",
                "The menu flickers",
                "No chat, files, model or account",
                "Nothing is posted until you submit",
                "Esc Back",
            ] {
                assert!(page.contains(text), "{page}");
            }
            press(app.report.as_mut().unwrap(), KeyCode::Enter);
            let page = screen(&app, width, height);
            let link = &app.report.as_ref().unwrap().review.as_ref().unwrap().link;
            assert!(
                page.replace([' ', '\n'], "").contains(link.as_str()),
                "{page}"
            );
        }
    }
}

#[test]
fn the_clipboard_sequence_holds_the_link() {
    for (plain, coded) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(base64(plain.as_bytes()), coded);
    }
    let mut out = vec![];
    copy("foo", &mut out).unwrap();
    assert!(out.starts_with(b"\x1b]52;c;Zm9v\x07"));
}
