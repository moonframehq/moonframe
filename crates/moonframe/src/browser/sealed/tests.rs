use {
    super::{Reported, State, Work, read, sealed},
    moonframe_core::{
        Chord, Data, Document, DocumentScroll, DocumentScrollTo, DocumentSource, Look,
    },
};

fn element(editable: bool, scroll_to: Option<DocumentScroll>) -> Document {
    Document {
        look: Look::default(),
        id: "acme".into(),
        source: DocumentSource::Html(String::new()),
        link: Some(Data::from("link")),
        held: false,
        scroll: Some(Data::from("scroll")),
        scroll_to: scroll_to.map(|to| DocumentScrollTo { to, seq: Data::Nil }),
        select: Some(Data::from("select")),
        editable,
        change: Some(Data::from("change")),
        done: Some(Data::from("done")),
        find: None,
        find_index: None,
        found: Some(Data::from("found")),
        app_keys: Vec::new(),
    }
}

fn field(msg: &Data, key: &str) -> Option<Data> {
    match msg {
        Data::Map(map) => map.get(key).cloned(),
        _ => None,
    }
}

#[test]
fn nothing_loads_until_the_view_is_sealed() {
    let mut state = State::default();
    state.update(&element(false, None), "<p>acme</p>", false);
    assert_eq!(state.work(None), Work::default());
    state.seal();
    let work = state.work(None);
    assert_eq!(work.load, Some(sealed("<p>acme</p>")));
    assert_eq!(work.dark, Some(false));
    // Loaded and told its look: nothing more until it changes.
    assert_eq!(state.work(Some(false)), Work::default());
    state.update(&element(false, None), "<p>acme</p>", true);
    assert_eq!(state.work(Some(false)).dark, Some(true));
}

#[test]
fn once_loaded_it_takes_the_editing_switch_and_scrolls_once() {
    let mut state = State::default();
    state.seal();
    state.update(
        &element(true, Some(DocumentScroll::Id("part".into()))),
        "<p>a</p>",
        false,
    );
    assert!(state.work(Some(false)).load.is_some());
    // Not loaded yet: the calls wait.
    assert!(state.work(Some(false)).calls.is_empty());
    state.loaded();
    let calls = state.work(Some(false)).calls;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "setEditable");
    assert_eq!(calls[1], ("scrollToId", serde_json::json!("part")));
    assert!(state.work(Some(false)).calls.is_empty());
    // The same request again does nothing; a new one scrolls.
    state.update(
        &element(true, Some(DocumentScroll::Id("part".into()))),
        "<p>a</p>",
        false,
    );
    assert!(state.work(Some(false)).calls.is_empty());
    state.update(
        &element(true, Some(DocumentScroll::Y(40.0))),
        "<p>a</p>",
        false,
    );
    assert_eq!(state.work(Some(false)).calls, vec![(
        "scrollToY",
        serde_json::json!(40.0)
    )]);
}

#[test]
fn the_html_an_editor_reported_does_not_load_again() {
    let mut state = State::default();
    state.seal();
    state.update(&element(true, None), "<p>a</p>", false);
    state.work(Some(false));
    state.loaded();
    state.work(Some(false));
    let changed = state
        .report(Reported::Change {
            html: "<p>ab</p>".into(),
            large: false,
        })
        .unwrap();
    assert_eq!(field(&changed, "html"), Some(Data::from("<p>ab</p>")));
    assert_eq!(field(&changed, "msg"), Some(Data::from("change")));
    // The mod keeps it and gives it back: the caret stays where it is.
    state.update(&element(true, None), "<p>ab</p>", false);
    assert_eq!(state.work(Some(false)).load, None);
    // The HTML from before the edit loads again: a reset.
    state.update(&element(true, None), "<p>a</p>", false);
    assert_eq!(state.work(Some(false)).load, Some(sealed("<p>a</p>")));
    // Something else entirely loads.
    state.update(&element(true, None), "<p>new</p>", false);
    assert_eq!(state.work(Some(false)).load, Some(sealed("<p>new</p>")));
}

#[test]
fn an_edit_too_large_to_give_back_says_so() {
    let mut state = State::default();
    state.seal();
    state.update(&element(true, None), "<p>a</p>", false);
    state.work(Some(false));
    let large = state
        .report(Reported::Change {
            html: String::new(),
            large: true,
        })
        .unwrap();
    assert!(field(&large, "html").is_none());
    assert!(
        matches!(field(&large, "error"), Some(Data::String(error)) if error.contains("larger"))
    );
    let over = "a".repeat(moonframe_core::MAX_HTML + 1);
    let done = state
        .report(Reported::Done {
            html: over,
            large: false,
            edited: true,
        })
        .unwrap();
    assert!(field(&done, "error").is_some());
    // The view's document stays the mod's: nothing reloads.
    assert_eq!(state.work(Some(false)).load, None);
}

#[test]
fn edits_are_told_only_while_editable() {
    let mut state = State::default();
    state.update(&element(false, None), "<p>a</p>", false);
    let done = || Reported::Done {
        html: "x".into(),
        large: false,
        edited: true,
    };
    assert_eq!(state.report(done()), None);
    state.update(&element(true, None), "<p>a</p>", false);
    let done = state.report(done()).unwrap();
    assert_eq!(field(&done, "html"), Some(Data::from("x")));
}

#[test]
fn reports_become_the_messages_asked_for() {
    let mut state = State::default();
    state.update(&element(false, None), "", false);
    let link = state
        .report(Reported::link("https://acme.example/", "Acme"))
        .unwrap();
    assert_eq!(
        field(&link, "url"),
        Some(Data::from("https://acme.example/"))
    );
    // Without `held`, nothing of the click is told.
    assert_eq!(field(&link, "clicks"), None);
    let scroll = state
        .report(Reported::Scroll {
            y: 120.4,
            height: 300.0,
            content: 900.0,
        })
        .unwrap();
    assert_eq!(field(&scroll, "y"), Some(Data::Number(120.0)));
    assert_eq!(field(&scroll, "content_height"), Some(Data::Number(900.0)));
    let select = state
        .report(Reported::Select {
            text: "acme".into(),
            x: 1.0,
            y: 2.0,
            width: 3.0,
            height: 4.0,
        })
        .unwrap();
    assert_eq!(field(&select, "text"), Some(Data::from("acme")));
    assert_eq!(field(&select, "width"), Some(Data::Number(3.0)));
}

#[test]
fn only_what_the_script_reports_is_read() {
    assert_eq!(
        read(r#"{"kind":"link","url":"https://acme.example/"}"#),
        Some(Reported::Link {
            url: "https://acme.example/".into(),
            text: String::new(),
            shift: false,
            alt: false,
            ctrl: false,
            meta: false,
            detail: 0,
        })
    );
    assert_eq!(
        read(
            r#"{"kind":"link","url":"x","text":"","shift":false,"alt":true,"ctrl":false,"meta":false,"detail":2}"#
        ),
        Some(Reported::Link {
            url: "x".into(),
            text: String::new(),
            shift: false,
            alt: true,
            ctrl: false,
            meta: false,
            detail: 2,
        })
    );
    assert_eq!(read(r#"{"kind":"open","url":"x"}"#), None);
    assert_eq!(read(r#"{"kind":"link","url":"x","extra":1}"#), None);
    assert_eq!(read("not json"), None);
    let huge = format!(
        r#"{{"kind":"change","html":"{}"}}"#,
        "a".repeat(super::MAX_REPORT)
    );
    assert_eq!(read(&huge), None);
}

#[test]
fn html_the_mod_leaves_as_it_was_keeps_the_edits() {
    let mut state = State::default();
    state.seal();
    let mut only_done = element(true, None);
    only_done.change = None;
    state.update(&only_done, "<p>a</p>", false);
    state.work(Some(false));
    state.loaded();
    state.work(Some(false));
    // Edited, with no `change` asked for: the mod's HTML stays as it was.
    assert_eq!(
        state.report(Reported::Change {
            html: "<p>ab</p>".into(),
            large: false,
        }),
        None
    );
    state.update(&only_done, "<p>a</p>", false);
    assert_eq!(state.work(Some(false)).load, None);
}

#[test]
fn done_says_whether_the_page_was_typed_into() {
    let mut state = State::default();
    state.update(&element(true, None), "<p>a</p>", false);
    for edited in [false, true] {
        let done = state
            .report(Reported::Done {
                html: "<p>a</p>".into(),
                large: false,
                edited,
            })
            .unwrap();
        assert_eq!(field(&done, "edited"), Some(Data::Bool(edited)));
        assert_eq!(field(&done, "msg"), Some(Data::from("done")));
    }
    assert_eq!(
        read(r#"{"kind":"done","html":"<p>a</p>","edited":true}"#),
        Some(Reported::Done {
            html: "<p>a</p>".into(),
            large: false,
            edited: true
        })
    );
}

fn finding(query: Option<&str>, index: Option<usize>) -> Document {
    Document {
        find: query.map(str::to_owned),
        find_index: index,
        ..element(false, None)
    }
}

#[test]
fn the_script_finds_what_the_element_asks_after_each_load() {
    let mut state = State::default();
    state.seal();
    state.update(&finding(Some("acme"), Some(2)), "<p>a</p>", false);
    let calls = |state: &mut State| state.work(Some(false)).calls;
    // Not loaded yet: it waits.
    assert!(calls(&mut state).is_empty());
    state.loaded();
    let asked = serde_json::json!({ "query": "acme", "index": 2 });
    assert!(calls(&mut state).contains(&("setFind", asked.clone())));
    // Asked once; a new index or query is asked again.
    assert!(
        calls(&mut state)
            .iter()
            .all(|(function, _)| *function != "setFind")
    );
    state.update(&finding(Some("acme"), Some(3)), "<p>a</p>", false);
    assert_eq!(calls(&mut state), vec![(
        "setFind",
        serde_json::json!({ "query": "acme", "index": 3 })
    )]);
    // Cleared: told so.
    state.update(&finding(None, None), "<p>a</p>", false);
    assert_eq!(calls(&mut state), vec![(
        "setFind",
        serde_json::json!({ "query": "", "index": 0 })
    )]);
    // A new document starts its script afresh: asked again once it loads.
    state.update(&finding(Some("acme"), Some(1)), "<p>b</p>", false);
    let work = state.work(Some(false));
    assert!(work.load.is_some() && work.calls.is_empty());
    state.loaded();
    assert!(
        calls(&mut state)
            .iter()
            .any(|(function, _)| *function == "setFind")
    );
}

#[test]
fn a_document_without_find_asks_nothing_and_tells_its_count() {
    let mut state = State::default();
    state.seal();
    state.update(&element(false, None), "<p>a</p>", false);
    state.work(Some(false));
    state.loaded();
    assert!(
        state
            .work(Some(false))
            .calls
            .iter()
            .all(|(function, _)| *function != "setFind")
    );
    assert_eq!(
        read(r#"{"kind":"found","count":3}"#),
        Some(Reported::Found { count: 3 })
    );
    let found = state.report(Reported::Found { count: 3 }).unwrap();
    assert_eq!(field(&found, "msg"), Some(Data::from("found")));
    assert_eq!(field(&found, "count"), Some(Data::Number(3.0)));
}

fn with_keys(names: &[&str]) -> Document {
    Document {
        app_keys: names
            .iter()
            .map(|name| Chord::parse_typed(name).unwrap())
            .collect(),
        ..element(false, None)
    }
}

fn calls(state: &mut State) -> Vec<(&'static str, serde_json::Value)> {
    state.work(Some(false)).calls
}

#[test]
fn the_script_is_given_the_app_keys_after_each_load_and_as_they_change() {
    let mut state = State::default();
    state.seal();
    state.update(&with_keys(&["/", "alt-down", "shift-j"]), "<p>a</p>", false);
    // Not loaded yet: the keys wait.
    assert!(calls(&mut state).is_empty());
    state.loaded();
    let keys = serde_json::json!([
        { "key": "/", "alt": false, "shift": false },
        { "key": "down", "alt": true, "shift": false },
        { "key": "j", "alt": false, "shift": true },
    ]);
    assert!(calls(&mut state).contains(&("setAppKeys", keys.clone())));
    // Given once.
    assert!(calls(&mut state).is_empty());
    state.update(&with_keys(&["/", "alt-down", "shift-j"]), "<p>a</p>", false);
    assert!(calls(&mut state).is_empty());
    // A changed list is given again; none at all, as an empty one.
    state.update(&with_keys(&["escape"]), "<p>a</p>", false);
    assert_eq!(calls(&mut state), vec![(
        "setAppKeys",
        serde_json::json!([{ "key": "escape", "alt": false, "shift": false }])
    )]);
    state.update(&with_keys(&[]), "<p>a</p>", false);
    assert_eq!(calls(&mut state), vec![(
        "setAppKeys",
        serde_json::json!([])
    )]);
    // A new load starts the script without them: it is given them again.
    state.update(&with_keys(&["escape"]), "<p>b</p>", false);
    let work = state.work(Some(false));
    assert!(work.load.is_some() && work.calls.is_empty());
    state.loaded();
    assert!(
        calls(&mut state)
            .iter()
            .any(|(function, _)| *function == "setAppKeys")
    );
}

#[test]
fn a_document_without_app_keys_gives_the_script_none() {
    let mut state = State::default();
    state.seal();
    state.update(&element(false, None), "<p>a</p>", false);
    state.work(Some(false));
    state.loaded();
    assert!(
        calls(&mut state)
            .iter()
            .all(|(function, _)| *function != "setAppKeys")
    );
}

#[test]
fn a_key_is_read_from_the_script_and_taken_only_if_listed() {
    let key = |key: &str, alt, shift| Reported::Key {
        key: key.into(),
        alt,
        shift,
    };
    assert_eq!(
        read(r#"{"kind":"key","key":"down","alt":true,"shift":false}"#),
        Some(key("down", true, false))
    );
    assert_eq!(
        read(r#"{"kind":"key","key":"/"}"#),
        Some(key("/", false, false))
    );
    assert_eq!(read(r#"{"kind":"key","key":"/","ctrl":true}"#), None);
    assert_eq!(read(r#"{"kind":"key"}"#), None);

    let mut state = State::default();
    state.update(&with_keys(&["/", "?", "alt-down", "shift-j"]), "", false);
    let taken = |state: &State, key: &str, alt, shift| state.app_key(key, alt, shift).cloned();
    let chord = |name: &str| Some(Chord::parse_typed(name).unwrap());
    assert_eq!(taken(&state, "/", false, false), chord("/"));
    assert_eq!(taken(&state, "?", false, false), chord("?"));
    assert_eq!(taken(&state, "down", true, false), chord("alt-down"));
    assert_eq!(taken(&state, "j", false, true), chord("shift-j"));
    // Not listed, or not with these modifiers: the page's word is not enough.
    assert_eq!(taken(&state, "down", false, false), None);
    assert_eq!(taken(&state, "j", false, false), None);
    assert_eq!(taken(&state, "/", true, false), None);
    assert_eq!(taken(&state, "escape", false, false), None);
    // A key is never a message for the mod.
    assert_eq!(state.report(key("/", false, false)), None);
    // A chord held with cmd, which a host could give in Rust, is never taken.
    state.update(&with_keys(&["cmd-k"]), "", false);
    assert_eq!(taken(&state, "k", false, false), None);
}

#[test]
fn an_edited_document_hands_the_app_no_key() {
    let mut state = State::default();
    state.update(
        &Document {
            editable: true,
            ..with_keys(&["/", "escape"])
        },
        "",
        false,
    );
    assert_eq!(state.app_key("/", false, false), None);
    assert_eq!(state.app_key("escape", false, false), None);
    state.update(&with_keys(&["/", "escape"]), "", false);
    assert_eq!(
        state.app_key("/", false, false),
        Some(&Chord::parse_typed("/").unwrap())
    );
}

#[test]
fn with_held_a_link_says_the_keys_held_and_how_it_was_clicked() {
    let mut state = State::default();
    let mut asked = element(false, None);
    asked.held = true;
    state.update(&asked, "", false);
    let alt = state
        .report(Reported::Link {
            url: "https://acme.example/".into(),
            text: "Acme".into(),
            shift: false,
            alt: true,
            ctrl: false,
            meta: true,
            detail: 1,
        })
        .unwrap();
    assert_eq!(field(&alt, "alt"), Some(Data::Bool(true)));
    assert_eq!(field(&alt, "cmd"), Some(Data::Bool(true)));
    assert_eq!(
        field(&alt, "secondary"),
        cfg!(target_os = "macos").then_some(Data::Bool(true))
    );
    // Only the keys held are there.
    assert_eq!(field(&alt, "shift"), None);
    assert_eq!(field(&alt, "clicks"), Some(Data::Integer(1)));
    assert_eq!(field(&alt, "text"), Some(Data::from("Acme")));
    // A key press on a focused link: 0 clicks.
    let pressed = state
        .report(Reported::Link {
            url: "https://acme.example/".into(),
            text: String::new(),
            shift: false,
            alt: false,
            ctrl: false,
            meta: false,
            detail: 0,
        })
        .unwrap();
    assert_eq!(field(&pressed, "clicks"), Some(Data::Integer(0)));
    assert_eq!(field(&pressed, "alt"), None);
}

#[test]
fn a_view_built_in_place_of_a_lost_one_shows_what_it_did() {
    let mut state = State::default();
    state.seal();
    state.update(&element(true, None), "<p>a</p>", false);
    state.work(None);
    state.loaded();
    // An edit the mod has not given back.
    state.report(Reported::Change {
        html: "<p>ab</p>".into(),
        large: false,
    });
    state.lost();
    state.update(&element(true, None), "<p>a</p>", false);
    assert_eq!(state.work(None), Work::default());
    state.seal();
    let work = state.work(None);
    assert_eq!(work.load, Some(sealed("<p>ab</p>")));
    assert_eq!(work.dark, Some(false));
    assert_eq!(state.work(Some(false)).load, None);
    // Unless the mod gave other HTML meanwhile.
    state.lost();
    state.update(&element(true, None), "<p>new</p>", false);
    state.seal();
    assert_eq!(state.work(None).load, Some(sealed("<p>new</p>")));
}
