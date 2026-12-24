//! What Simple shows of its agent's msgvault searches (`examples/simple`):
//! `mail-window` in a chat's window, and the card in the chat.
use {
    super::*,
    crate::{AppLayer, Roots, SHELL},
};

const WINDOW: &str = "shell/mail-window#mail";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The window's list alone, drawn by a shell of its own.
fn window() -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"local mail_window = use "mail-window"
        return mod { view = function() return mail_window { id = "mail" } end }"#,
    );
    let roots = [
        root().join("app"),
        root().join("examples/projects"),
        root().join("examples/simple"),
        user.path().to_owned(),
    ];
    let ws = Workspace::open(Roots::new(roots), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (user, ws)
}

/// What the provider was sent, with who asked.
fn asked(ws: &mut Workspace) -> Vec<(String, Data)> {
    let mut out = ws.take_outbox();
    out.retain(|(to, ..)| to == "msgvault");
    out.into_iter().map(|(_, from, msg)| (from, msg)).collect()
}

fn hear(ws: &mut Workspace, to: &str, msg: Data) {
    ws.send("provider:msgvault", to, msg);
}

fn text(ws: &Workspace, slot: &str) -> String {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    format!("{:?}", ws.slot(slot).unwrap().view().unwrap())
}

fn row(id: i64, from: &str, subject: &str, day: &str) -> Data {
    Data::map([
        ("id", Data::Integer(id)),
        ("from", from.into()),
        ("subject", subject.into()),
        ("text", "It fits!".into()),
        ("sent", format!("{day}T10:00:00Z").as_str().into()),
        ("year", Data::Integer(day[..4].parse().unwrap())),
        ("day", day.into()),
        ("date", day[2..].into()),
        ("size", "84k".into()),
        ("files", (id == 1).into()),
    ])
}

fn search(text: &str, state: &str, found: i64) -> Data {
    Data::map([
        ("text", text.into()),
        ("state", state.into()),
        ("found", Data::Integer(found)),
        ("read", Data::Integer(2)),
        ("years", Data::Integer(4)),
        ("reading", Data::Integer(2024)),
    ])
}

/// Two searches: the first found both messages, the second still runs.
fn mail(look: &str) -> Data {
    let hit = |query: i64, id: i64| Data::List(vec![Data::Integer(query), Data::Integer(id)]);
    let fields = [
        ("state", "ready".into()),
        ("afresh", true.into()),
        ("look", look.into()),
        ("beside", false.into()),
        ("first", Data::Integer(2023)),
        ("last", Data::Integer(2026)),
        (
            "searches",
            Data::List(vec![
                search("lave-linge", "done", 2),
                search("darty", "running", 1),
            ]),
        ),
        (
            "rows",
            Data::List(vec![
                row(2, "Leo Martin", "Re: laundry", "2026-02-03"),
                row(1, "Darty", "Votre facture", "2025-03-14"),
            ]),
        ),
        ("hits", Data::List(vec![hit(1, 2), hit(1, 1), hit(2, 1)])),
    ];
    Data::map([("mail", Data::map(fields))])
}

#[test]
fn both_looks_show_the_searches_and_what_they_found() {
    for look in ["comfortable", "console"] {
        let (_user, mut ws) = window();
        assert_eq!(asked(&mut ws), [(
            WINDOW.to_owned(),
            Data::map([("watch", true.into())])
        )]);
        hear(&mut ws, WINDOW, mail(look));
        let view = text(&ws, WINDOW);
        for shown in ["Reading 2024", "2 of 4 years", "lave-linge", "darty"] {
            assert!(view.contains(shown), "{look}: {shown}");
        }
        assert_eq!(view.contains("MSGVAULT"), look == "console");
        ws.send(WINDOW, WINDOW, "look".into());
        let other = if look == "console" {
            "comfortable"
        } else {
            "console"
        };
        assert_eq!(asked(&mut ws)[0].1, Data::map([("look", other.into())]));
        ws.send(WINDOW, WINDOW, "stop".into());
        assert_eq!(asked(&mut ws)[0].1, Data::map([("stop", true.into())]));
    }
}

#[test]
fn a_message_opens_and_its_files_are_asked_for_by_place() {
    for look in ["comfortable", "console"] {
        opens(look);
    }
}

fn opens(look: &str) {
    let (_user, mut ws) = window();
    hear(&mut ws, WINDOW, mail(look));
    asked(&mut ws);
    // The second search found only one of the two, which the keys then move to.
    ws.send(WINDOW, WINDOW, Data::map([("query", Data::Integer(2))]));
    ws.send(WINDOW, WINDOW, "enter".into());
    ws.send(WINDOW, WINDOW, "enter".into());
    assert_eq!(asked(&mut ws)[0].1, Data::map([("open", Data::Integer(1))]));
    let file = |name: &str, opens: bool| {
        Data::map([
            ("name", name.into()),
            ("size", "84k".into()),
            ("opens", opens.into()),
        ])
    };
    let message = Data::map([
        ("id", Data::Integer(1)),
        ("subject", "Votre facture".into()),
        ("from", "Darty".into()),
        ("to", "You".into()),
        ("cc", "".into()),
        ("date", "Fri 14 Mar 2025".into()),
        ("text", "Merci pour votre achat.".into()),
        ("cut", false.into()),
        (
            "files",
            Data::List(vec![file("a.zip", false), file("b.pdf", true)]),
        ),
    ]);
    hear(&mut ws, WINDOW, Data::map([("message", message)]));
    let view = text(&ws, WINDOW);
    for shown in ["Merci pour votre achat.", "a.zip", "b.pdf"] {
        assert!(view.contains(shown), "{look}: {shown}");
    }
    // One that does not open is only saved.
    ws.send(WINDOW, WINDOW, "first-show".into());
    assert!(asked(&mut ws).is_empty());
    for (act, place) in [("save", 1), ("show", 2)] {
        ws.send(WINDOW, WINDOW, Data::map([(act, Data::Integer(place))]));
        let file = Data::map([("id", Data::Integer(1)), ("file", Data::Integer(place))]);
        assert_eq!(asked(&mut ws)[0].1, Data::map([(act, file)]));
    }
    // Nothing of the mail is in the state, which is kept on disk.
    let state = format!("{:?}", ws.slot(WINDOW).unwrap().state().unwrap());
    assert!(
        !state.contains("facture") && !state.contains("Merci"),
        "{state}"
    );
}

#[test]
fn it_says_why_there_is_no_list() {
    let (_user, mut ws) = window();
    for (state, says) in [
        ("empty", "Nothing searched yet"),
        ("asking", "May the agent"),
        ("off", "Turn it on in Settings"),
        ("unavailable", "No mail to show"),
    ] {
        let told = Data::map([("state", state.into()), ("afresh", true.into())]);
        hear(&mut ws, WINDOW, Data::map([("mail", told)]));
        assert!(text(&ws, WINDOW).contains(says), "{state}");
    }
}

/// Simple itself, with one chat whose agent called `tool`.
fn simple(tool: &str) -> (tempfile::TempDir, Workspace) {
    let user = tempfile::tempdir().unwrap();
    let app = AppLayer {
        path: root().join("examples/simple"),
        keep: Vec::new(),
    };
    let roots = Roots::profile(
        root().join("app"),
        [root().join("examples/projects")],
        Some(app),
        None,
        user.path().to_owned(),
    );
    let mut ws = Workspace::open(roots, false);
    let item = Data::map([
        ("type", "tool".into()),
        ("id", "t1".into()),
        ("kind", "other".into()),
        ("title", tool.into()),
        ("status", "done".into()),
    ]);
    let group = Data::map([
        ("type", "tools".into()),
        ("key", "g1".into()),
        ("title", "Searched".into()),
        ("status", "done".into()),
        ("items", Data::List(vec![item])),
    ]);
    let view = Data::map([
        ("status", "idle".into()),
        ("accepts", true.into()),
        ("rows", Data::List(vec![group])),
    ]);
    let chat = Data::map([
        ("id", "c1".into()),
        ("owner", SHELL.into()),
        ("cwd", "/mods/window-7".into()),
        ("status", "live".into()),
        ("view", view),
    ]);
    let service = Data::map([
        ("available", true.into()),
        ("default", "claude".into()),
        ("cwd", "/mods".into()),
        ("chats", Data::List(vec![chat])),
    ]);
    ws.set_host("chat", service);
    ws.set_host("msgvault", Data::map([("available", true.into())]));
    ws.take_outbox();
    ws.send(
        SHELL,
        SHELL,
        Data::map([
            ("started", Data::Integer(1)),
            ("chat", "c1".into()),
            ("cwd", "/mods/window-7".into()),
            ("prompt", "Find it".into()),
        ]),
    );
    (user, ws)
}

#[test]
fn a_chat_shows_its_search_and_opens_it_in_its_window() {
    let (_user, mut ws) = simple("mcp__moonframe-msgvault__mail_search");
    let sent = asked(&mut ws);
    let board = |more: (&str, Data)| Data::map([("board", "window-7".into()), more]);
    // Whatever the number had before is another chat's.
    assert!(sent.contains(&(SHELL.to_owned(), Data::map([("revoke", "window-7".into())]))));
    let watch = board(("watch", true.into()));
    let card = sent
        .iter()
        .find(|(_, msg)| *msg == watch)
        .unwrap()
        .0
        .clone();
    assert_eq!(crate::agent_mod(&card), SHELL, "{card}");
    hear(&mut ws, &card, mail("comfortable"));
    assert!(text(&ws, &card).contains("Show all 2 in a window"));
    ws.send(&card, &card, "all".into());
    assert_eq!(asked(&mut ws)[0].1, board(("window", true.into())));
    // One the agent uses for something else says so.
    let made = Data::map([
        ("window", "window-7".into()),
        ("error", "It is taken.".into()),
    ]);
    hear(&mut ws, &card, Data::map([("made", made)]));
    assert!(text(&ws, &card).contains("It is taken."));
    ws.send(
        SHELL,
        SHELL,
        Data::map([("forget", "c1".into()), ("window", Data::Integer(7))]),
    );
    let revoke = Data::map([("revoke", "window-7".into())]);
    assert!(asked(&mut ws).iter().any(|(_, msg)| *msg == revoke));
}

#[test]
fn a_chat_that_searched_nothing_has_no_card() {
    let (_user, mut ws) = simple("Read notes.md");
    assert!(
        !asked(&mut ws)
            .iter()
            .any(|(_, msg)| msg.get("watch").is_some())
    );
}
