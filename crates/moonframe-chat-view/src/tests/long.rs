//! Long chats: a view of the last rows says the same as one of them all,
//! and costs what it shows.

use {super::*, std::time::Instant};

/// A chat of `count` entries as agents write them: prompts, thoughts, calls
/// with their output, edits, sub-agents with steps, answers with and without
/// suggestions, and notices.
fn long(count: usize) -> Transcript {
    let answer = "Some **bold** words, a [link](https://example.com), and `code`.\n".repeat(12);
    let output = "a line of a command's output\n".repeat(20);
    let kinds = (0..count).map(|at| {
        let id = format!("call-{at}");
        let with = |kind, parent: Option<usize>, content| {
            EntryKind::Tool(Tool {
                content,
                parent: parent.map(|parent| format!("call-{parent}")),
                ..tool(&id, kind, "cargo test --workspace", ToolStatus::Completed)
            })
        };
        let text = || {
            vec![ToolContent::Text {
                text: output.clone(),
            }]
        };
        match at % 16 {
            0 => user(&format!("prompt {at}")),
            1 | 6 => thought("**Looking** at the tests"),
            2 => with(ToolKind::Execute, None, text()),
            3 => with(ToolKind::Subagent, None, text()),
            // A step of the call before, one of its call past the answer
            // that follows, and one whose call the chat has not.
            4 => with(ToolKind::Read, Some(at - 1), text()),
            9 => with(ToolKind::Search, Some(at - 6), text()),
            10 => with(ToolKind::Read, Some(count + at), text()),
            5 => with(ToolKind::Edit, None, vec![ToolContent::Diff {
                new: format!("{output}one\ntwo\n"),
                old: Some(output.clone()),
                path: format!("src/{}.rs", at % 7),
            }]),
            7 => agent("::next Only a suggestion"),
            8 => agent(&answer),
            11 => EntryKind::Notice {
                answers: Vec::new(),
                details: None,
                level: herdr_chat_protocol::NoticeLevel::Info,
                text: "Compacted".to_owned(),
            },
            12 | 13 => thought("On its own"),
            14 => agent(&format!("{answer}::next Go on")),
            _ => turn(4000, TurnEnd::Done, Some(1200)),
        }
    });
    transcript(kinds.collect())
}

#[test]
fn a_view_of_the_last_rows_is_the_end_of_a_view_of_all() {
    // Every place a chat may end at, idle and working.
    for count in 0..70 {
        for status in [Status::Idle, Status::Working] {
            let mut transcript = long(count);
            transcript.status = status;
            let all = prepare(&transcript, &Limits {
                rows: usize::MAX,
                ..Limits::FULL
            });
            assert_eq!(all.hidden, 0);
            for rows in [0, 1, 4, 20] {
                let some = prepare(&transcript, &Limits {
                    rows,
                    ..Limits::FULL
                });
                let step = (rows / 4).max(1);
                let kept = some.rows.len();
                assert!(kept <= rows && (some.hidden == 0 || kept + step > rows));
                assert_eq!(some.hidden + some.rows.len(), all.rows.len());
                assert_eq!(some.rows, all.rows[some.hidden..]);
                assert_eq!((&some.last, &some.reply), (&all.last, &all.reply));
            }
        }
    }
}

#[test]
fn the_first_row_kept_moves_a_quarter_at_a_time() {
    let firsts: std::collections::BTreeSet<u64> = (200..300)
        .map(|count| {
            let view = prepare(
                &transcript((0..count).map(|at| user(&at.to_string())).collect()),
                &Limits {
                    rows: 40,
                    ..Limits::FULL
                },
            );
            assert!((31..=40).contains(&view.rows.len()));
            view.hidden as u64
        })
        .collect();
    assert_eq!(
        Vec::from_iter(firsts),
        (160..=260).step_by(10).collect::<Vec<_>>()
    );
}

#[test]
fn pages_of_older_rows_are_those_of_a_view_of_all() {
    let transcript = long(700);
    let limits = Limits {
        rows: 9,
        ..Limits::FULL
    };
    let all = prepare(&transcript, &Limits {
        rows: usize::MAX,
        ..Limits::FULL
    });
    let mut before = EntryId(u64::MAX);
    let mut read: Vec<Row> = Vec::new();
    loop {
        let page = page(&transcript.entries, before, false, &limits);
        assert!(page.rows.len() <= 9);
        read.splice(0..0, page.rows);
        if !page.more {
            break;
        }
        let first = serde_json::to_value(&read[0]).unwrap();
        before = EntryId(first["key"].as_str().unwrap()[1..].parse().unwrap());
    }
    assert_eq!(read, all.rows);
    // Cut in the middle of a group, that group is left for the page before.
    let cut = page(&transcript.entries[3..40], EntryId(u64::MAX), true, &limits);
    assert!(cut.more);
    let short = page(&transcript.entries[3..6], EntryId(u64::MAX), true, &limits);
    assert_eq!(short.rows.len(), 1, "all there is shows");
    assert_eq!(
        page(&transcript.entries, EntryId(1), false, &limits),
        Page::default()
    );
}

#[test]
fn a_long_group_counts_what_it_does_not_list() {
    let edit = |at: usize| {
        EntryKind::Tool(Tool {
            content: vec![ToolContent::Diff {
                new: "one\ntwo\n".to_owned(),
                old: None,
                path: format!("src/{}.rs", at % 2),
            }],
            ..tool(
                &format!("c{at}"),
                ToolKind::Edit,
                "edit",
                ToolStatus::Completed,
            )
        })
    };
    let limits = Limits {
        group: 3,
        ..Limits::FULL
    };
    let view = prepare(&transcript((0..10).map(edit).collect()), &limits);
    let group = group(&view.rows[0]);
    assert_eq!((group.count, group.items.len(), group.more), (10, 3, 7));
    let added: Vec<_> = group.files.iter().map(|file| file.added).collect();
    assert_eq!(added, [Some(10), Some(10)]);
}

/// What preparing a long chat's view costs, the list's preview included:
/// `cargo test --release -p moonframe-chat-view prepare_cost -- --ignored --nocapture`
#[test]
#[ignore = "a timing, run by hand"]
fn prepare_cost() {
    const ROUNDS: usize = 200;
    for count in [200, 2_000, 20_000] {
        let transcript = long(count);
        for (name, limits) in [("shown", Limits::FULL), ("in a list", Limits::SHORT)] {
            let mut took = Vec::new();
            for round in 0..ROUNDS + 20 {
                let started = Instant::now();
                std::hint::black_box(prepare(&transcript, &limits));
                if round >= 20 {
                    took.push(started.elapsed());
                }
            }
            took.sort();
            println!(
                "{count} entries, {name}: p50 {:?}, p95 {:?}",
                took[ROUNDS / 2],
                took[ROUNDS * 95 / 100]
            );
        }
    }
}
