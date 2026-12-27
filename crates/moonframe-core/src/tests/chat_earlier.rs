//! Reading back in a long chat: the pages before the rows `agent-chat`'s view
//! has, which its list draws above them.
use super::*;

const CHAT: &str = "shell/agent-chat#test";
const LIST: &str = "transcript";
/// The rows of a page the provider gives.
const PAGE: usize = 60;

/// An app that draws the chat `c` of `app.chat`, whose view has the rows
/// `shown` of a conversation, all of them unfolded.
fn app(dir: &Path, shown: std::ops::Range<usize>) -> Workspace {
    write(
        dir,
        "main.luau",
        r#"
local chat = use "agent-chat"
return mod { view = function() return chat { id = "test", chat = "c" } end }
"#,
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open(
        crate::Roots::bundled(root, vec![], crate::AppLayer {
            path: dir.into(),
            keep: vec![],
        }),
        false,
    );
    ws.set_host("chat", service(shown));
    ws.take_outbox();
    ws
}

/// Messages of a page, each so long that four pages are more than what is
/// kept as another is asked for.
fn rows(range: std::ops::Range<usize>) -> Data {
    let long = "long ".repeat(1_050);
    messages(range, |at| format!("message {at}. {long}"))
}

fn messages(range: std::ops::Range<usize>, text: impl Fn(usize) -> String) -> Data {
    let row = |at: usize| {
        Data::map([
            (
                "type",
                if at.is_multiple_of(2) {
                    "user"
                } else {
                    "answer"
                }
                .into(),
            ),
            ("key", format!("e{at}").as_str().into()),
            ("text", text(at).as_str().into()),
        ])
    };
    Data::List(range.map(row).collect())
}

fn service(shown: std::ops::Range<usize>) -> Data {
    let hidden = i64::try_from(shown.start).unwrap();
    let view = Data::map([
        ("status", "idle".into()),
        ("accepts", true.into()),
        ("hidden", Data::Integer(hidden)),
        ("rows", messages(shown, |at| format!("now {at}."))),
    ]);
    let chat = Data::map([
        ("id", "c".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    Data::map([
        ("available", true.into()),
        ("chats", Data::List(vec![chat])),
    ])
}

/// Every row the list has, built a window at a time.
fn drawn(ws: &mut Workspace) -> String {
    let count = ws.list(CHAT, LIST).unwrap().count;
    let mut said = String::new();
    for start in (0..count).step_by(100) {
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
        let window = crate::ListWindow { start, len: 100 };
        ws.set_list_window(CHAT, LIST, window);
        let list = ws.list(CHAT, LIST).unwrap();
        said += &format!("{:?}", &list.rows[start - list.start..]);
    }
    said
}

/// The messages the pages show, by number.
fn read(ws: &mut Workspace) -> Vec<usize> {
    let said = drawn(ws);
    let numbers = said.split("message ").skip(1);
    let mut read: Vec<usize> = numbers
        .filter_map(|rest| rest.split('.').next()?.parse().ok())
        .collect();
    read.dedup();
    read
}

fn says(ws: &mut Workspace, text: &str) -> bool {
    drawn(ws).contains(text)
}

fn button(end: &str) -> Data {
    Data::map([("read", end.into())])
}

/// Clicks `button`, and answers what it asks as the provider does.
fn click(ws: &mut Workspace, end: &str) {
    ws.send(CHAT, CHAT, button(end));
    // Another click while it loads asks nothing more.
    ws.send(CHAT, CHAT, button(end));
    let asked = ws.take_outbox();
    let [(provider, from, msg)] = &asked[..] else {
        panic!("asked once: {asked:?}");
    };
    assert_eq!((provider.as_str(), from.as_str()), ("chat", CHAT));
    assert_eq!(msg.get("chat"), Some(&"c".into()));
    let Some(Data::String(key)) = msg.get("earlier") else {
        panic!("no row named")
    };
    let end: usize = key[1..].parse().unwrap();
    let start = end.saturating_sub(PAGE);
    let answer = Data::map([
        ("reply", msg.get("id").unwrap().clone()),
        ("ok", true.into()),
        ("rows", rows(start..end)),
        ("more", (start > 0).into()),
        ("missing", false.into()),
    ]);
    ws.send("provider:chat", CHAT, answer);
}

fn range(from: usize, to: usize) -> Vec<usize> {
    (from..to).collect()
}

#[test]
fn a_long_chat_reads_back_to_its_start_and_forward_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 400..600);
    assert!(says(&mut ws, "Show earlier (400)"));
    click(&mut ws, "earlier");
    assert_eq!(read(&mut ws), range(340, 400));
    for _ in 0..3 {
        click(&mut ws, "earlier");
    }
    assert_eq!(read(&mut ws), range(160, 400));
    assert!(!says(&mut ws, "messages between"));
    // Only so many stay: the newest go as older ones come.
    while says(&mut ws, "Show earlier") {
        click(&mut ws, "earlier");
    }
    assert_eq!(read(&mut ws), range(0, 220));
    while says(&mut ws, "messages between") {
        click(&mut ws, "later");
    }
    assert_eq!(read(&mut ws), range(160, 400));
    assert!(says(&mut ws, "Show earlier"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn rows_the_view_lets_go_of_meanwhile_can_be_shown() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 400..600);
    click(&mut ws, "earlier");
    // The chat went on.
    ws.set_host("chat", service(450..650));
    assert!(says(&mut ws, "messages between"));
    click(&mut ws, "later");
    assert_eq!(read(&mut ws), range(340, 450));
    assert!(!says(&mut ws, "messages between"));
    // Further than a page: what is read starts over next to the view.
    ws.set_host("chat", service(800..1000));
    click(&mut ws, "later");
    assert_eq!(read(&mut ws), range(740, 800));
    assert!(says(&mut ws, "Show earlier"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// Answers the one page asked for with `rows`; where it was to end.
fn answer(ws: &mut Workspace, rows: Data) -> String {
    let asked = ws.take_outbox();
    let [(_, _, msg)] = &asked[..] else {
        panic!("asked once: {asked:?}");
    };
    let Some(Data::String(before)) = msg.get("earlier") else {
        panic!("no row named")
    };
    let answer = Data::map([
        ("reply", msg.get("id").unwrap().clone()),
        ("ok", true.into()),
        ("rows", rows),
        ("more", true.into()),
    ]);
    ws.send("provider:chat", CHAT, answer);
    before.to_string()
}

#[test]
fn a_page_that_comes_back_shorter_is_filled_in() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 400..600);
    for _ in 0..5 {
        click(&mut ws, "earlier");
    }
    assert_eq!(read(&mut ws), range(100, 340));
    // The chat let go of the rows before 371 since, so its transcript has
    // only the end of the page that went.
    ws.send(CHAT, CHAT, button("later"));
    assert_eq!(answer(&mut ws, rows(371..400)), "e400");
    // The rest is asked for by itself, before anything shows. The page
    // furthest from it went.
    assert_eq!(read(&mut ws), range(160, 340));
    assert_eq!(answer(&mut ws, rows(311..371)), "e371");
    assert_eq!(read(&mut ws), range(160, 371));
    assert!(says(&mut ws, "messages between"));
    click(&mut ws, "later");
    assert_eq!(read(&mut ws), range(160, 400));
    assert!(!says(&mut ws, "messages between"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn rows_the_view_has_again_are_drawn_once() {
    let dir = tempfile::tempdir().unwrap();
    // A chat shown small, for want of room, then whole again.
    let mut ws = app(dir.path(), 396..400);
    click(&mut ws, "earlier");
    click(&mut ws, "earlier");
    assert_eq!(read(&mut ws), range(276, 396));
    ws.set_host("chat", service(300..400));
    assert_eq!(read(&mut ws), range(276, 300));
    assert!(!says(&mut ws, "messages between"));
    click(&mut ws, "earlier");
    assert_eq!(read(&mut ws), range(216, 300));
    // All of them, with a page on its way.
    ws.send(CHAT, CHAT, button("earlier"));
    ws.set_host("chat", service(100..300));
    assert!(read(&mut ws).is_empty());
    assert_eq!(answer(&mut ws, rows(156..216)), "e216");
    assert!(read(&mut ws).is_empty());
    click(&mut ws, "earlier");
    assert_eq!(read(&mut ws), range(40, 100));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn pages_to_bring_back_end_where_the_view_begins() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 400..600);
    for _ in 0..6 {
        click(&mut ws, "earlier");
    }
    assert_eq!(read(&mut ws), range(40, 280));
    // The view has some of those that went: 280 to 300 are left between.
    ws.set_host("chat", service(300..500));
    click(&mut ws, "later");
    assert_eq!(read(&mut ws), range(100, 300));
    assert!(!says(&mut ws, "messages between"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_page_the_view_comes_to_have_leaves_the_others() {
    // The pages end before 340, and the one on its way is of 340 to 400.
    // Where the view begins by then, and what shows.
    for (first, wanted) in [
        (251, range(160, 251)),
        (340, range(160, 340)),
        (371, range(160, 371)),
        (400, range(160, 400)),
        (450, range(160, 400)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut ws = app(dir.path(), 400..600);
        for _ in 0..5 {
            click(&mut ws, "earlier");
        }
        ws.send(CHAT, CHAT, button("later"));
        ws.set_host("chat", service(first..first + 200));
        assert_eq!(answer(&mut ws, rows(340..400)), "e400");
        assert_eq!(read(&mut ws), wanted, "the view from {first}");
        assert!(ws.take_outbox().is_empty(), "nothing more is asked");
        assert_eq!(says(&mut ws, "messages between"), first == 450);
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
}

#[test]
fn a_page_all_in_the_view_is_asked_for_again_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 400..600);
    for _ in 0..5 {
        click(&mut ws, "earlier");
    }
    ws.send(CHAT, CHAT, button("later"));
    ws.set_host("chat", service(360..560));
    // Shorter than what is missing, and all of it in the view.
    assert_eq!(answer(&mut ws, rows(371..400)), "e400");
    assert_eq!(read(&mut ws), range(160, 340));
    assert_eq!(answer(&mut ws, rows(300..360)), "e360");
    assert_eq!(read(&mut ws), range(160, 360));
    assert!(!says(&mut ws, "messages between"));
}

#[test]
fn a_group_that_spans_where_the_pages_end_takes_the_place_of_its_part() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 400..600);
    for _ in 0..5 {
        click(&mut ws, "earlier");
    }
    // The pages end with e339, and the row e338 now goes on to e344.
    ws.send(CHAT, CHAT, button("later"));
    let (Data::List(mut back), Data::List(after)) = (rows(330..339), rows(345..400)) else {
        unreachable!()
    };
    back.extend(after);
    answer(&mut ws, Data::List(back));
    let mut wanted = range(160, 339);
    wanted.extend(345..400);
    assert_eq!(read(&mut ws), wanted);
}

#[test]
fn rows_between_that_were_not_kept_are_said_to_be_missing() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 400..600);
    for _ in 0..5 {
        click(&mut ws, "earlier");
    }
    ws.send(CHAT, CHAT, button("later"));
    assert_eq!(answer(&mut ws, rows(371..400)), "e400");
    assert_eq!(answer(&mut ws, rows(0..0)), "e371");
    assert!(says(&mut ws, "The messages between were not kept"));
    // Those after them still come.
    click(&mut ws, "later");
    assert!(read(&mut ws).ends_with(&range(371, 400)));
    assert!(!says(&mut ws, "messages between"));
}

#[test]
fn the_output_of_an_older_call_opens() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 100..300);
    ws.send(CHAT, CHAT, button("earlier"));
    let call = |key: &str, output: Option<&str>| {
        let mut call = vec![
            ("type", "tool".into()),
            ("id", key.into()),
            ("kind", "execute".into()),
            ("title", "cargo test".into()),
            ("status", "done".into()),
            ("detail", "the end of it".into()),
            ("more_files", Data::Integer(60)),
        ];
        call.extend(output.map(|key| ("output_key", key.into())));
        Data::map(call)
    };
    let group = Data::map([
        ("type", "tools".into()),
        ("key", "e90".into()),
        ("title", "Ran 2 commands".into()),
        ("status", "done".into()),
        ("count", Data::Integer(2)),
        (
            "items",
            Data::List(vec![call("a", Some("e90")), call("b", None)]),
        ),
    ]);
    answer(&mut ws, Data::List(vec![group]));
    ws.send(CHAT, CHAT, Data::map([("fold", "e90".into())]));
    assert!(says(&mut ws, "Expand output"));
    assert!(says(&mut ws, "60 more files"));
    let inspect = |key: &str, fetch: bool| {
        Data::map([
            ("inspect", key.into()),
            ("page", Data::Integer(0)),
            ("fetch", fetch.into()),
        ])
    };
    ws.send(CHAT, CHAT, inspect("e90", true));
    let asked = ws.take_outbox();
    let [(_, _, msg)] = &asked[..] else {
        panic!("asked once: {asked:?}");
    };
    assert_eq!(msg.get("tool_output"), Some(&"e90".into()));
    assert_eq!(msg.get("chat"), Some(&"c".into()));
    let answer = Data::map([
        ("reply", msg.get("id").unwrap().clone()),
        ("ok", true.into()),
        ("text", "all of the output".into()),
        ("more", true.into()),
    ]);
    ws.send("provider:chat", CHAT, answer);
    assert!(says(&mut ws, "all of the output") && says(&mut ws, "Collapse output"));
    // One read from disk has only the end that came with it.
    ws.send(CHAT, CHAT, inspect("b", false));
    assert!(ws.take_outbox().is_empty());
    assert!(!says(&mut ws, "all of the output") && says(&mut ws, "Collapse output"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

/// A diagram draws as a card in an older message too, and once: where it was
/// first shown, of the messages read.
#[test]
fn a_diagram_shown_in_an_older_message_draws_there() {
    const CARD: &str = "\"card-agent-plan-json\"";
    let group = |key: &str| {
        let shown = Data::map([("id", "plan".into()), ("run", "new".into())]);
        Data::map([
            ("type", "tools".into()),
            ("key", key.into()),
            ("title", "Diagram".into()),
            ("status", "done".into()),
            ("diagrams", Data::List(vec![shown])),
        ])
    };
    let node = Data::map([("id", "a".into()), ("label", "A".into())]);
    let document = Data::map([
        ("nodes", Data::List(vec![node])),
        ("edges", Data::List(vec![])),
    ]);
    let diagram = Data::map([
        ("id", "plan".into()),
        ("key", "agent/plan.json".into()),
        ("from", "agent".into()),
        ("run", "new".into()),
        ("title", "Plan".into()),
        ("document", document),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 100..110);
    ws.set_host(
        "diagrams",
        Data::map([("diagrams", Data::List(vec![diagram]))]),
    );
    ws.send(CHAT, CHAT, button("earlier"));
    answer(&mut ws, Data::List(vec![group("e90")]));
    let said = drawn(&mut ws);
    assert_eq!(said.matches(CARD).count(), 1);
    assert!(said.find(CARD) < said.find("now 100."), "above the view");
    // An older one still showed it first.
    ws.send(CHAT, CHAT, button("earlier"));
    let mut page = vec![group("e80")];
    let Data::List(rest) = messages(81..90, |at| format!("message {at}.")) else {
        unreachable!()
    };
    page.extend(rest);
    answer(&mut ws, Data::List(page));
    let said = drawn(&mut ws);
    assert_eq!(said.matches(CARD).count(), 1);
    assert!(said.find(CARD) < said.find("message 81."));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_page_that_fails_says_so_and_may_be_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 100..300);
    ws.send(CHAT, CHAT, button("earlier"));
    let asked = ws.take_outbox();
    let answer = Data::map([
        ("reply", asked[0].2.get("id").unwrap().clone()),
        ("ok", false.into()),
        ("error", "the chat disconnected before answering".into()),
    ]);
    ws.send("provider:chat", CHAT, answer);
    assert!(says(&mut ws, "the chat disconnected"));
    click(&mut ws, "earlier");
    assert_eq!(read(&mut ws), range(40, 100));
    assert!(!says(&mut ws, "the chat disconnected"));
}

/// The largest pages the provider sends, all the way back, as the chat goes
/// on: an instance has only so much memory.
#[test]
fn the_largest_pages_leave_room_to_draw() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 2_000..2_200);
    for page in 0..8_usize {
        ws.send(CHAT, CHAT, button("earlier"));
        let end = 2_000 - page * 40;
        let text = |at: usize| format!("message {at}. {}", "x".repeat(12 * 1024));
        assert_eq!(
            answer(&mut ws, messages(end - 40..end, text)),
            format!("e{end}")
        );
        for more in 0..5 {
            ws.set_host("chat", service(2_000..2_200 + more));
        }
        assert!(ws.problems().is_empty(), "page {page}: {:?}", ws.problems());
        assert!(read(&mut ws).starts_with(&range(end - 40, end)));
    }
}

/// What a chat pays for the pages read back in it: as each streamed change
/// arrives, and as a page does. Run by hand:
/// `cargo test --release -p moonframe-core --lib earlier_pages_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn earlier_pages_cost() {
    const ROUNDS: usize = 200;
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 19_800..20_000);
    for pages in 0..=20 {
        if pages > 0 {
            ws.send(CHAT, CHAT, button("earlier"));
            let end = 19_860 - pages * PAGE;
            let page = messages(end..end + PAGE, |at| format!("message {at}."));
            let started = std::time::Instant::now();
            answer(&mut ws, page);
            println!("page {pages} arrives in {:?}", started.elapsed());
        }
        if pages % 5 > 0 {
            continue;
        }
        let mut took: Vec<_> = (0..ROUNDS)
            .map(|round| {
                let mut service = service(19_800..20_000);
                if let Data::Map(fields) = &mut service {
                    fields.insert("round".into(), Data::Integer(round as i64));
                }
                let started = std::time::Instant::now();
                ws.set_host("chat", service);
                started.elapsed()
            })
            .collect();
        took.sort();
        println!(
            "{pages} pages read: a change takes p50 {:?}, p95 {:?}",
            took[ROUNDS / 2],
            took[ROUNDS * 95 / 100]
        );
    }
}
