//! The shipped feed reader through real instance routing: what it asks the
//! provider, and what it does with the answers.

use super::*;

const READER: &str = "shell/feed-reader#news";

fn map(fields: &[(&str, Data)]) -> Data {
    Data::map(
        fields
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone())),
    )
}

fn entry(id: &str, feed: &str, read: bool) -> Data {
    map(&[
        ("id", id.into()),
        ("feed", feed.into()),
        ("title", format!("Entry {id}").into()),
        ("excerpt", "".into()),
        ("time", 1_798_099_200.into()),
        ("read", read.into()),
        ("starred", false.into()),
    ])
}

fn feeds(ws: &mut Workspace, entries: Vec<Data>) {
    let feed = |id: &str, title: &str| {
        map(&[
            ("id", id.into()),
            ("title", title.into()),
            ("host", "example.com".into()),
            ("unread", 1.into()),
        ])
    };
    ws.set_host(
        "feeds",
        map(&[
            ("available", true.into()),
            ("refreshing", false.into()),
            ("unread", 2.into()),
            (
                "feeds",
                Data::List(vec![feed("1", "Alpha"), feed("2", "Beta")]),
            ),
            ("entries", Data::List(entries)),
        ]),
    );
}

fn fixture(props: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "main.luau",
        &format!(
            r#"local reader = use "feed-reader"
return mod {{ view = function() return reader {{ id = "news", {props} }} end }}"#
        ),
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open(crate::Roots::new([root, dir.path().to_owned()]), false);
    feeds(&mut ws, vec![
        entry("8", "1", false),
        entry("7", "2", false),
    ]);
    ws.take_outbox();
    (dir, ws)
}

/// What the reader sends the provider for `msg`, a control's or an answer.
fn say(ws: &mut Workspace, msg: Data) -> Vec<Data> {
    ws.send(READER, READER, msg);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let mut out = ws.take_outbox();
    out.retain(|(to, ..)| to == "feeds");
    out.into_iter()
        .map(|(_, from, msg)| {
            assert_eq!(from.to_string(), READER);
            msg
        })
        .collect()
}

fn shown(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(READER).unwrap().view().unwrap())
}

fn article(id: &str) -> Data {
    let article = map(&[
        ("id", id.into()),
        ("feed", "1".into()),
        ("title", format!("Whole {id}").into()),
        ("time", 1_798_099_200.into()),
        ("html", "<p>Hello</p>".into()),
        ("text", "Hello".into()),
    ]);
    map(&[
        ("reply", format!("open {id}").into()),
        ("ok", true.into()),
        ("article", article),
    ])
}

#[test]
fn an_article_opens_and_a_late_answer_is_dropped() {
    let (_dir, mut ws) = fixture("");
    let asked = say(&mut ws, map(&[("open", "8".into())]));
    assert_eq!(asked[0].get("open"), Some(&"8".into()));
    say(&mut ws, map(&[("open", "7".into())]));
    say(&mut ws, article("8"));
    assert!(!shown(&ws).contains("Whole 8"), "left for another since");
    say(&mut ws, article("7"));
    assert!(shown(&ws).contains("Whole 7"));
    let asked = say(&mut ws, map(&[("star", true.into())]));
    assert_eq!(asked[0].get("star"), Some(&"7".into()));
    assert_eq!(asked[0].get("on"), Some(&true.into()));
}

#[test]
fn a_feed_is_followed_and_a_refusal_shows() {
    let (_dir, mut ws) = fixture("");
    say(&mut ws, "adding".into());
    let typed = map(&[("msg", "address".into()), ("value", "example.com".into())]);
    say(&mut ws, typed);
    let asked = say(&mut ws, "add".into());
    assert_eq!(asked[0].get("add"), Some(&"example.com".into()));
    assert!(say(&mut ws, "add".into()).is_empty(), "once at a time");
    let refused = [
        ("reply", "add".into()),
        ("ok", false.into()),
        ("error", "No feed there".into()),
    ];
    say(&mut ws, map(&refused));
    assert!(shown(&ws).contains("No feed there"));
    assert_eq!(
        say(&mut ws, "add".into()).len(),
        1,
        "what was typed is kept"
    );
    let followed = [
        ("reply", "add".into()),
        ("ok", true.into()),
        ("feed", "2".into()),
    ];
    say(&mut ws, map(&followed));
    let asked = say(&mut ws, "read-all".into());
    assert_eq!(
        asked[0].get("read_all"),
        Some(&"2".into()),
        "on the new feed"
    );
}

#[test]
fn a_feed_goes_only_once_the_user_agrees() {
    let (_dir, mut ws) = fixture("");
    assert!(say(&mut ws, map(&[("remove", "1".into())])).is_empty());
    assert!(shown(&ws).contains("Unfollow Alpha?"));
    assert!(say(&mut ws, "keep".into()).is_empty());
    say(&mut ws, map(&[("remove", "1".into())]));
    let asked = say(&mut ws, "unfollow".into());
    assert_eq!(asked[0].get("remove"), Some(&"1".into()));
}

#[test]
fn a_side_panel_shows_one_column_and_the_way_back() {
    let (_dir, mut ws) = fixture("compact = true");
    assert!(
        !shown(&ws).contains("Follow a feed"),
        "the feeds are a page away"
    );
    say(&mut ws, map(&[("page", "feeds".into())]));
    assert!(shown(&ws).contains("Follow a feed"));
    say(&mut ws, map(&[("open", "8".into())]));
    say(&mut ws, article("8"));
    assert!(shown(&ws).contains("Whole 8"));
}

#[test]
fn another_mod_cannot_drive_it() {
    let (_dir, mut ws) = fixture("");
    ws.send(
        READER,
        "stranger",
        map(&[("add", "https://a.example".into())]),
    );
    ws.send(READER, "stranger", "refresh".into());
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != "feeds"));
}

const FOLLOW: &str = r#"follow = { { url = "https://a.example/x.xml", title = "Morning Tide" } }"#;
const TIDE: &str = "https://a.example/x.xml";

fn known(feed: Option<&str>) -> Data {
    map(&[
        ("reply", format!("followed {TIDE}").into()),
        ("ok", true.into()),
        ("address", TIDE.into()),
        ("feed", feed.map_or(Data::Nil, Into::into)),
    ])
}

fn followed(field: &str, value: &str, ok: bool) -> Data {
    map(&[
        ("reply", format!("follow {TIDE}").into()),
        ("ok", ok.into()),
        (field, value.into()),
    ])
}

#[test]
fn a_feed_asked_for_is_followed_and_opens() {
    let (_dir, mut ws) = fixture(FOLLOW);
    assert!(shown(&ws).contains("Getting Morning Tide"));
    let asked = say(&mut ws, known(None));
    assert_eq!(asked[0].get("add"), Some(&TIDE.into()));
    say(&mut ws, followed("feed", "2", true));
    let view = shown(&ws);
    assert!(!view.contains("Getting Morning Tide"));
    assert!(
        view.contains("Entry 7") && !view.contains("Entry 8"),
        "Beta's only"
    );
}

#[test]
fn one_followed_already_opens_and_is_not_fetched_again() {
    let (_dir, mut ws) = fixture(FOLLOW);
    assert!(say(&mut ws, known(Some("2"))).is_empty());
    assert!(!shown(&ws).contains("Entry 8"));
    // Opened again, it stays where the user left it.
    say(&mut ws, map(&[("view", "all".into())]));
    ws.reload();
    say(&mut ws, known(Some("2")));
    assert!(shown(&ws).contains("Entry 8"));
}

#[test]
fn a_feed_that_fails_says_why_and_can_be_tried_again() {
    let (_dir, mut ws) = fixture(FOLLOW);
    say(&mut ws, known(None));
    say(&mut ws, followed("error", "The server answered 403", false));
    let view = shown(&ws);
    assert!(view.contains("The server answered 403 (a.example)"));
    assert!(view.contains("Entry 8"), "the others still show");
    let asked = say(&mut ws, map(&[("retry", TIDE.into())]));
    assert_eq!(asked[0].get("add"), Some(&TIDE.into()));
}

#[test]
fn one_unfollowed_is_not_brought_back_and_one_added_opens() {
    let (dir, mut ws) = fixture(FOLLOW);
    say(&mut ws, known(Some("2")));
    say(&mut ws, map(&[("remove", "2".into())]));
    say(&mut ws, "unfollow".into());
    assert!(!shown(&ws).contains("Getting"));
    // The agent writes the window again, with one more feed.
    let main = dir.path().join("main.luau");
    let text = fs::read_to_string(&main).unwrap();
    let more = text.replace("follow = {", r#"follow = { "https://b.example/y.xml", "#);
    fs::write(&main, more).unwrap();
    ws.reload();
    let mut out = ws.take_outbox();
    out.retain(|(to, ..)| to == "feeds");
    let asked: Vec<_> = out
        .iter()
        .filter_map(|(.., msg)| msg.get("followed"))
        .collect();
    assert_eq!(asked, [&Data::from("https://b.example/y.xml")]);
    let answer = [
        ("reply", "follow https://b.example/y.xml".into()),
        ("ok", true.into()),
        ("feed", "1".into()),
    ];
    say(&mut ws, map(&answer));
    let view = shown(&ws);
    assert!(
        view.contains("Entry 8") && !view.contains("Entry 7"),
        "Alpha's only"
    );
}

#[test]
fn it_opens_on_the_first_listed_whichever_comes_first() {
    let (_dir, mut ws) =
        fixture(r#"follow = { "https://b.example/y.xml", "https://a.example/x.xml" }"#);
    say(&mut ws, followed("feed", "2", true));
    assert!(shown(&ws).contains("Entry 8"), "on all until then");
    let answer = [
        ("reply", "follow https://b.example/y.xml".into()),
        ("ok", true.into()),
        ("feed", "1".into()),
    ];
    say(&mut ws, map(&answer));
    let view = shown(&ws);
    assert!(
        view.contains("Entry 8") && !view.contains("Entry 7"),
        "Alpha's only"
    );
}

#[test]
fn an_old_refusal_leaves_the_article_opened_since() {
    let (_dir, mut ws) = fixture("");
    say(&mut ws, map(&[("open", "8".into())]));
    say(&mut ws, map(&[("open", "7".into())]));
    let refused = [
        ("reply", "open 8".into()),
        ("ok", false.into()),
        ("error", "It is no longer there".into()),
    ];
    say(&mut ws, map(&refused));
    assert!(!shown(&ws).contains("no longer there"));
    say(&mut ws, article("7"));
    assert!(shown(&ws).contains("Whole 7"));
}

#[test]
fn a_feed_that_cannot_be_asked_for_stops_waiting() {
    let (_dir, mut ws) = fixture(FOLLOW);
    let refused = [
        ("reply", format!("followed {TIDE}").into()),
        ("ok", false.into()),
        ("error", "This is not a web address".into()),
    ];
    assert!(say(&mut ws, map(&refused)).is_empty());
    let view = shown(&ws);
    assert!(!view.contains("Getting Morning Tide"));
    assert!(view.contains("This is not a web address") && view.contains("Try again"));
}

#[test]
fn one_followed_elsewhere_opens_as_it_joins_the_window() {
    let (dir, mut ws) = fixture(FOLLOW);
    say(&mut ws, known(Some("2")));
    let main = dir.path().join("main.luau");
    let text = fs::read_to_string(&main).unwrap();
    let more = text.replace("follow = {", r#"follow = { "https://b.example/y.xml", "#);
    fs::write(&main, more).unwrap();
    ws.reload();
    say(&mut ws, known(Some("2")));
    assert!(
        !shown(&ws).contains("Entry 8"),
        "the listed one moves nothing"
    );
    let answer = [
        ("reply", "followed https://b.example/y.xml".into()),
        ("ok", true.into()),
        ("feed", "1".into()),
    ];
    say(&mut ws, map(&answer));
    let view = shown(&ws);
    assert!(
        view.contains("Entry 8") && !view.contains("Entry 7"),
        "Alpha's only"
    );
}

#[test]
fn a_feed_on_its_way_leaves_the_article_being_read() {
    let (_dir, mut ws) = fixture(&format!("compact = true, {FOLLOW}"));
    say(&mut ws, known(None));
    say(&mut ws, map(&[("open", "8".into())]));
    say(&mut ws, article("8"));
    say(&mut ws, followed("feed", "2", true));
    assert!(shown(&ws).contains("Whole 8"));
}

#[test]
fn a_build_without_html_shows_every_word() {
    let (_dir, mut ws) = fixture("");
    let read = |ws: &mut Workspace, text: String| {
        say(ws, map(&[("open", "8".into())]));
        let Data::Map(mut answer) = article("8") else {
            panic!("no answer");
        };
        let Some(Data::Map(article)) = answer.get_mut("article") else {
            panic!("no article");
        };
        article.insert("text".into(), text.into());
        say(ws, Data::Map(answer));
        shown(ws)
    };
    let view = read(&mut ws, format!("{}end", "é".repeat(9000)));
    assert_eq!(view.matches('é').count(), 9000);
    assert!(view.contains("end"));
    let view = read(&mut ws, "a line\n".repeat(3000) + "the last");
    assert!(view.contains("the last"));
}

#[test]
fn an_address_entered_while_connecting_waits_for_explicit_follow() {
    let (_dir, mut ws) = fixture("sidebar = false");
    ws.set_host("feeds", Data::Nil);
    assert!(shown(&ws).contains("Website or feed address"));
    let url = "https://example.org/blog";
    assert!(
        say(
            &mut ws,
            map(&[("msg", "address".into()), ("value", url.into())])
        )
        .is_empty()
    );
    feeds(&mut ws, Vec::new());
    assert!(shown(&ws).contains(url));
    let out = ws.take_outbox();
    assert!(!out.iter().any(|(to, ..)| to == "feeds"));
    let requests = say(&mut ws, "add".into());
    assert_eq!(requests[0].get("add"), Some(&url.into()));
}
