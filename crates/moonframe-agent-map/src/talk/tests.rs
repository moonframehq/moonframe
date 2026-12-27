use super::*;

const MINUTE: i64 = 60_000;

fn agent(id: &str, name: Option<&str>, parent: Option<&str>) -> serde_json::Value {
    serde_json::json!({
        "id": id, "app": "claude", "name": name, "parent": parent,
        "folder": "/work/moonmail", "since": null,
    })
}

fn said(at: i64, from: &str, to: &str, kind: serde_json::Value, words: &str) -> serde_json::Value {
    let party = |name: &str| match name {
        "you" => serde_json::json!("user"),
        "memory" => serde_json::json!({ "shared": "memory" }),
        id => serde_json::json!({ "agent": id }),
    };
    let words = match words {
        "sealed" => serde_json::json!("sealed"),
        words => serde_json::json!({ "said": { "text": words, "cut": false } }),
    };
    serde_json::json!({
        "id": format!("{at}{from}{to}"), "at": at * MINUTE, "from": party(from), "to": party(to),
        "kind": kind, "words": words,
    })
}

fn talk(messages: Vec<serde_json::Value>) -> Talk {
    let written = serde_json::json!({
        "from": 0, "at": 1440 * MINUTE,
        "agents": [
            agent("mail", Some("Mail\nsearch"), None),
            agent("find", Some("Find the index"), Some("mail")),
            agent("deep", None, Some("find")),
            agent("crew", None, None),
        ],
        "messages": messages,
    });
    Talk::read(&written.to_string()).unwrap()
}

fn day() -> Talk {
    talk(vec![
        said(1, "you", "mail", "prompt".into(), "Why is\n search slow?"),
        said(2, "mail", "find", "task".into(), "sealed"),
        said(3, "find", "deep", "task".into(), "Look there"),
        said(4, "find", "mail", "answer".into(), "It skips old mail."),
        said(5, "crew", "mail", "message".into(), "Is it done?"),
        said(6, "mail", "you", "reply".into(), "Fixed."),
        said(7, "mail", "mail", "woken".into(), ""),
    ])
}

fn names(talk: &Talk) -> Vec<&str> {
    talk.people.iter().map(|person| &*person.name).collect()
}

#[test]
fn everyone_has_a_name_and_a_chat() {
    let talk = day();
    assert_eq!(names(&talk), [
        "You",
        "Mail search",
        "Find the index",
        "Sub-agent",
        "moonmail"
    ]);
    let chats: Vec<usize> = talk.people.iter().map(|person| person.chat).collect();
    assert_eq!(chats, [0, 1, 1, 1, 4], "a sub-agent's sub-agent too");
    assert_eq!(&*talk.lines[0].words, "Why is search slow?");
    assert!(talk.lines[1].sealed && talk.lines[1].words.is_empty());
}

#[test]
fn a_message_belongs_to_the_chat_it_is_about() {
    let talk = day();
    let chats: Vec<usize> = talk.lines.iter().map(|line| talk.chat_of(line)).collect();
    assert_eq!(chats, [1, 1, 1, 1, 4, 1, 1]);
}

#[test]
fn a_parent_in_a_circle_ends() {
    let written = serde_json::json!({
        "from": 0, "at": 1, "agents": [agent("a", None, Some("b")), agent("b", None, Some("a"))],
        "messages": [said(0, "a", "b", "task".into(), "x")],
    });
    assert_eq!(Talk::read(&written.to_string()).unwrap().people.len(), 2);
}

#[test]
fn what_is_hidden_is_still_counted() {
    let talk = day();
    let mut shown = Shown::default();
    assert_eq!(Rows::new(&talk, shown).rows.len(), talk.lines.len());
    shown.toggle(Group::Talk);
    let rows = Rows::new(&talk, shown);
    assert_eq!(rows.rows.len(), 1, "the wake-up");
    assert_eq!(rows.counts[0], 6);
    shown.toggle(Group::Talk);
    shown.between = true;
    let rows = Rows::new(&talk, shown);
    let first: Vec<usize> = rows.rows.iter().map(Row::first).collect();
    assert_eq!(first, [1, 2, 3, 4]);
    assert_eq!(rows.between, 4);
}

#[test]
fn the_same_thing_done_again_soon_is_one_row() {
    let read = || serde_json::json!({ "shared": "read" });
    let talk = talk(vec![
        said(1, "mail", "find", "start".into(), "a"),
        said(2, "you", "crew", "prompt".into(), "Meanwhile"),
        said(3, "mail", "deep", "start".into(), "b"),
        said(4, "mail", "memory", read(), ""),
        said(5, "mail", "find", "start".into(), "c"),
        said(6, "crew", "crew", "woken".into(), ""),
        said(15, "crew", "crew", "woken".into(), ""),
        said(40, "crew", "crew", "woken".into(), ""),
    ]);
    let rows = Rows::new(&talk, Shown::default());
    let lines: Vec<&[usize]> = rows.rows.iter().map(|row| &row.lines[..]).collect();
    // Another chat's words do not part them; something else of its own does,
    // and so does a while.
    assert_eq!(lines, [&[0, 2][..], &[1], &[3], &[4], &[5, 6], &[7]]);
    let first = &rows.rows[0];
    assert_eq!(first.folded(&talk, 2 * MINUTE), None);
    assert_eq!(
        first.folded(&talk, 3 * MINUTE).as_deref(),
        Some("Started 2 chats")
    );
    assert_eq!(rows.said(&talk, 0), 0);
    assert_eq!(rows.said(&talk, 2 * MINUTE), 2);
}

#[test]
fn a_sequence_is_one_chat_with_its_sub_agents() {
    let talk = day();
    let rows = Rows::new(&talk, Shown::default());
    let crew = Sequence::new(&talk, &rows, 4);
    assert_eq!(crew.steps, [4]);
    assert_eq!(crew.columns, [Column::One(4), Column::One(1)]);
    let mail = Sequence::new(&talk, &rows, 1);
    assert_eq!(mail.steps, [0, 1, 2, 3, 4, 5, 6]);
    assert_eq!(mail.columns[..2], [Column::One(0), Column::One(1)]);
    assert_eq!(mail.ends(1, 0), Some((1, 0)));
}

#[test]
fn those_who_say_little_share_the_last_column() {
    let helpers: Vec<String> = (0..9).map(|n| format!("h{n}")).collect();
    let mut messages: Vec<_> = helpers
        .iter()
        .zip(1..)
        .map(|(id, at)| said(at, "mail", id, "message".into(), "x"))
        .collect();
    messages.push(said(20, "h8", "mail", "message".into(), "y"));
    let talk = talk(messages);
    let rows = Rows::new(&talk, Shown::default());
    let chat = Sequence::new(&talk, &rows, 0);
    assert_eq!(chat.columns.first(), Some(&Column::One(0)));
    assert_eq!(chat.columns[1], Column::One(9), "h8 says most");
    let Some(Column::Others(others)) = chat.columns.last() else {
        panic!("the others share one");
    };
    let alone = chat.columns.len() - 1;
    assert_eq!(alone + others, talk.people.len());
    assert_eq!(chat.ends(0, 8), Some((0, alone)));
}

#[test]
fn words_lose_the_marks_that_lay_them_out() {
    let cases = [
        (
            "## Done\n\n**All** of `just ci` passes.",
            "Done All of just ci passes.",
        ),
        (
            ":big[**It keeps** its [link]] now",
            "It keeps its [link] now",
        ),
        ("::button[Open](https://a.b) it", "Open it"),
        (
            "I opened [PR #7](https://a.b/7), see [it](https://a",
            "I opened PR #7, see it",
        ),
        (":big[[Done](https://a.b)] now", "Done now"),
        ("a[0](not a link)", "a[0](not a link)"),
        (
            "Merge #12 at 10:30, a[0] * 2",
            "Merge #12 at 10:30, a[0] * 2",
        ),
        ("** ``", ""),
    ];
    for (text, words) in cases {
        assert_eq!(plain(text), words);
    }
}

#[test]
fn a_mod_may_give_parents_without_end_or_a_time_without_one() {
    const MANY: usize = 200_000;
    let mut agents: Vec<_> = (0..MANY)
        .map(|at| agent(&at.to_string(), None, Some(&(at + 1).to_string())))
        .collect();
    // Two that started each other.
    agents.push(agent("one", None, Some("other")));
    agents.push(agent("other", None, Some("one")));
    let written = serde_json::json!({
        "from": i64::MIN, "at": i64::MAX, "agents": agents,
        "messages": [
            said(1, "you", "0", "task".into(), "x"),
            said(2, "you", "one", "task".into(), "x"),
        ],
    });
    let talk = Talk::read(&written.to_string()).unwrap();
    let chat = |line: usize| talk.chat_of(&talk.lines[line]);
    assert_eq!(chat(0), MANY + 1, "the last of them, whom no log holds");
    assert_eq!(chat(1), talk.lines[1].to);
    assert_eq!((talk.from, talk.at), (0, LONGEST));
}

#[test]
fn stepping_back_leaves_all_that_was_said_at_one_time() {
    let talk = talk(vec![
        said(1, "you", "mail", "prompt".into(), "a"),
        said(2, "mail", "crew", "message".into(), "b"),
        said(2, "crew", "mail", "message".into(), "c"),
        said(2, "mail", "you", "reply".into(), "d"),
    ]);
    let rows = Rows::new(&talk, Shown::default());
    let back = rows.before(&talk, rows.rows.len()).unwrap();
    assert_eq!((back, rows.said(&talk, back)), (MINUTE, 1));
    assert_eq!(rows.before(&talk, 1), None);
    assert_eq!(rows.before(&talk, 0), None);
}
