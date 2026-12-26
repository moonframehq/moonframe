//! Reading back in a long chat: the pages before those `agent-chat`'s view
//! has.
use super::*;

const CHAT: &str = "shell/agent-chat#test";
const EARLIER: &str = "shell/agent-chat#test/chat-earlier#earlier-c";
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
    for _ in 0..4 {
        ws.send(CHAT, CHAT, "show-earlier".into());
    }
    ws.take_outbox();
    ws
}

fn rows(range: std::ops::Range<usize>) -> Data {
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
            ("text", format!("message {at}.").as_str().into()),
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
        ("rows", rows(shown)),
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

/// The messages the pages show, by number.
fn read(ws: &Workspace) -> Vec<usize> {
    let view = ws.slot(EARLIER).and_then(|slot| slot.view()).unwrap();
    let said = format!("{view:?}");
    let numbers = said.split("message ").skip(1);
    let mut read: Vec<usize> = numbers
        .filter_map(|rest| rest.split('.').next()?.parse().ok())
        .collect();
    read.dedup();
    read
}

fn says(ws: &Workspace, text: &str) -> bool {
    let view = ws.slot(EARLIER).and_then(|slot| slot.view());
    format!("{view:?}").contains(text)
}

/// Clicks `button`, and answers what it asks as the provider does.
fn click(ws: &mut Workspace, button: &str) {
    ws.send(EARLIER, EARLIER, button.into());
    // Another click while it loads asks nothing more.
    ws.send(EARLIER, EARLIER, button.into());
    let asked = ws.take_outbox();
    let [(provider, from, msg)] = &asked[..] else {
        panic!("asked once: {asked:?}");
    };
    assert_eq!((provider.as_str(), from.as_str()), ("chat", EARLIER));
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
    ws.send("provider:chat", EARLIER, answer);
}

fn range(from: usize, to: usize) -> Vec<usize> {
    (from..to).collect()
}

#[test]
fn a_long_chat_reads_back_to_its_start_and_forward_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 400..600);
    assert!(says(&ws, "Show earlier (400)"));
    // Squeezed by the scroll box it is in, its rows would lie over the others.
    let Some(Node::Stack(column)) = ws.slot(EARLIER).and_then(crate::Slot::view) else {
        panic!("no column")
    };
    assert!(!column.frame.shrink);
    click(&mut ws, "earlier");
    assert_eq!(read(&ws), range(340, 400));
    for _ in 0..3 {
        click(&mut ws, "earlier");
    }
    assert_eq!(read(&ws), range(160, 400));
    assert!(!says(&ws, "messages between"));
    // Only so many stay: the newest go as older ones come.
    while says(&ws, "Show earlier") {
        click(&mut ws, "earlier");
    }
    assert_eq!(read(&ws), range(0, 220));
    while says(&ws, "messages between") {
        click(&mut ws, "later");
    }
    assert_eq!(read(&ws), range(160, 400));
    assert!(says(&ws, "Show earlier"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn rows_the_view_lets_go_of_meanwhile_can_be_shown() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 400..600);
    click(&mut ws, "earlier");
    // The chat went on.
    ws.set_host("chat", service(450..650));
    assert!(says(&ws, "messages between"));
    click(&mut ws, "later");
    assert_eq!(read(&ws), range(340, 450));
    assert!(!says(&ws, "messages between"));
    // Further than a page: what is read starts over next to the view.
    ws.set_host("chat", service(800..1000));
    click(&mut ws, "later");
    assert_eq!(read(&ws), range(740, 800));
    assert!(says(&ws, "Show earlier"));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
}

#[test]
fn a_page_that_fails_says_so_and_may_be_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 100..300);
    ws.send(EARLIER, EARLIER, "earlier".into());
    let asked = ws.take_outbox();
    let answer = Data::map([
        ("reply", asked[0].2.get("id").unwrap().clone()),
        ("ok", false.into()),
        ("error", "the chat disconnected before answering".into()),
    ]);
    ws.send("provider:chat", EARLIER, answer);
    assert!(says(&ws, "the chat disconnected"));
    click(&mut ws, "earlier");
    assert_eq!(read(&ws), range(40, 100));
    assert!(!says(&ws, "the chat disconnected"));
}

/// What a chat pays for the pages read back in it: as each streamed change
/// arrives, and as a page does. Run by hand:
/// `cargo test --release -p moonframe-core --lib earlier_pages_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn earlier_pages_cost() {
    const ROUNDS: usize = 400;
    let dir = tempfile::tempdir().unwrap();
    let mut ws = app(dir.path(), 19_800..20_000);
    for pages in 0..=4 {
        if pages > 0 {
            let started = std::time::Instant::now();
            click(&mut ws, "earlier");
            println!("page {pages} arrives in {:?}", started.elapsed());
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
