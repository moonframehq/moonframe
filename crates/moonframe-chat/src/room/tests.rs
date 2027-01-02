use {
    super::*,
    crate::output,
    herdr_chat_protocol::{
        Entry, EntryId, EntryKind, Status, Tool, ToolKind, ToolStatus, Transcript,
    },
    serde_json::json,
};

/// A chat of `turns` turns, each a prompt, a run of four calls and an answer.
pub(crate) fn busy(id: usize, turns: u64, phase: Phase) -> Chat {
    let mut transcript = Transcript::new("Claude");
    transcript.status = Status::Idle;
    for turn in 0..turns {
        let call = |step: u64| {
            EntryKind::Tool(Tool {
                call_id: format!("{turn}-{step}"),
                content: Vec::new(),
                kind: ToolKind::Execute,
                locations: Vec::new(),
                parent: None,
                started_ms: None,
                status: ToolStatus::Completed,
                title: format!("cargo test {step}"),
            })
        };
        let prompt = EntryKind::User {
            text: "Go on".to_owned(),
            files: 0,
            note: None,
            guest: None,
        };
        let answer = EntryKind::Agent {
            text: "Done.".to_owned(),
        };
        let kinds = [prompt, call(1), call(2), call(3), call(4), answer];
        for kind in kinds {
            let id = EntryId(transcript.entries.len() as u64);
            transcript.entries.push(Entry { id, kind });
        }
    }
    Chat {
        id: format!("c{id}"),
        owner: "shell".to_owned(),
        agent: "claude".to_owned(),
        cwd: "/".to_owned(),
        created: 0,
        pid: None,
        signing_birth: None,
        endpoint: None,
        session: None,
        thread_id: None,
        phase,
        context: None,
        fresh: false,
        unbriefed: false,
        validation: None,
        settings: None,
        given: Vec::new(),
        sheprds: false,
        transcript: Some(transcript),
        output_revisions: output::Revisions::default(),
        opened: crate::subagents::Opened::default(),
        cursor: None,
        writer: None,
        held: Vec::new(),
        closing: false,
        favorite: false,
        quiet: None,
        folder: None,
        host: None,
        past: crate::history::Past::default(),
        ran: Default::default(),
    }
}

fn ended() -> Phase {
    Phase::Ended("gone".to_owned())
}

/// What is shared with those of `ids` shown, the last one last, once a
/// provider took it.
fn taken(chats: &[Chat], ids: &[&str], raw: bool) -> Vec<Value> {
    let mut shown = Shown::default();
    ids.iter().for_each(|id| {
        shown.show(id, |_| false);
    });
    let mut whole = json!({ "agents": ["claude"], "chats": [] });
    whole["chats"] = json!(share(chats, &shown, raw, 0, &whole));
    assert!(values(&whole) <= MAX_ENTRIES);
    moonframe_providers::from_json(&whole).unwrap();
    whole["chats"].as_array().unwrap().clone()
}

fn rows(chat: &Value) -> usize {
    chat["view"]["rows"].as_array().map_or(0, Vec::len)
}

#[test]
fn a_few_chats_share_their_last_rows_and_the_one_in_focus_all() {
    let chats: Vec<Chat> = (0..24).map(|id| busy(id, 5, Phase::Live)).collect();
    let shared = taken(&chats, &["c3"], false);
    assert_eq!(rows(&shared[3]), 15);
    assert!(
        shared
            .iter()
            .enumerate()
            .all(|(at, chat)| at == 3 || rows(chat) == 4)
    );
}

#[test]
fn many_chats_share_less_and_are_never_refused() {
    for raw in [false, true] {
        // The oldest is in focus, and only the one before it is attached.
        let mut chats: Vec<Chat> = (0..198).map(|id| busy(id, 5, ended())).collect();
        chats.push(busy(198, 5, Phase::Live));
        chats.push(busy(199, 5, ended()));
        let shared = taken(&chats, &["c199"], raw);
        assert_eq!(shared.len(), 200);
        assert_eq!(rows(&shared[199]), 15);
        assert_eq!(rows(&shared[198]), 4);
        assert_eq!(rows(&shared[0]), 4);
        // The oldest of the others lost their rows, not their place.
        assert_eq!(rows(&shared[197]), 0);
        assert_eq!(shared[197]["id"], "c197");
        assert_eq!(shared[197]["status"], "ended");
    }
}

#[test]
fn every_chat_says_how_it_stands_before_any_shares_rows() {
    let chats: Vec<Chat> = (0..200).map(|id| busy(id, 5, Phase::Live)).collect();
    let shared = taken(&chats, &[], false);
    assert_eq!(rows(&shared[0]), 4);
    assert_eq!(rows(&shared[199]), 0);
    for chat in &shared {
        assert_eq!(chat["view"]["status"], "idle");
        assert_eq!(chat["view"]["last"], "Done.");
        assert_eq!(chat["view"]["newest"], "e29");
    }
}

#[test]
fn a_chat_in_focus_too_long_for_a_publish_shares_its_end() {
    let shared = taken(&[busy(0, 400, Phase::Live)], &["c0"], true);
    assert!(rows(&shared[0]) > 0);
}

#[test]
fn each_chat_shown_is_whole_even_where_the_others_lose_their_rows() {
    let mut chats: Vec<Chat> = (0..200).map(|id| busy(id, 5, ended())).collect();
    let shared = taken(&chats, &["c198", "c199"], false);
    assert_eq!((rows(&shared[198]), rows(&shared[199])), (15, 15));
    assert!((0..198).any(|at| rows(&shared[at]) == 0));
    // One too long to be whole beside the other keeps its last rows, and
    // every chat still says how it stands.
    chats[198] = busy(198, 400, ended());
    chats[199] = busy(199, 400, ended());
    let shared = taken(&chats, &["c198", "c199"], false);
    assert!(rows(&shared[198]) >= 4 && rows(&shared[199]) >= 4);
    assert!(shared.iter().all(|chat| chat["view"]["status"] == "idle"));
}

#[test]
fn chats_running_or_on_screen_say_whether_they_were_answered() {
    let mut chats: Vec<Chat> = (0..3).map(|id| busy(id, 1, ended())).collect();
    chats[2] = busy(2, 1, Phase::Live);
    let shared = taken(&chats, &["c1"], false);
    assert_eq!(shared[1]["view"]["answered"], true);
    assert_eq!(shared[2]["view"]["answered"], true);
    assert!(shared[0]["view"].get("answered").is_none());
    assert!(shared[1]["view"].get("ended").is_none());
}

/// What is kept a place for, such as a mark on each unread chat, still fits
/// once added: the room counts it before sharing the rest.
#[test]
fn what_is_reserved_still_fits_once_added() {
    let chats: Vec<Chat> = (0..200).map(|id| busy(id, 400, Phase::Live)).collect();
    let shown = Shown::default();
    let mut whole = json!({ "agents": ["claude"], "chats": [] });
    let shared = share_with_reserved(&chats, &shown, false, 0, &whole, chats.len());
    whole["chats"] = json!(shared);
    for chat in whole["chats"].as_array_mut().unwrap() {
        chat["unread"] = json!(true);
    }
    assert!(values(&whole) <= MAX_ENTRIES, "{}", values(&whole));
    moonframe_providers::from_json(&whole).unwrap();
}

/// What sharing the chats of two windows costs, four of them whole or all six:
/// the work of one publish, off the main thread, and how many values it holds.
#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-chat share_cost -- --ignored --nocapture"]
fn share_cost() {
    for turns in [5, 40, 400] {
        let chats: Vec<Chat> = (0..24).map(|id| busy(id, turns, Phase::Live)).collect();
        for count in [1, 4, 6, 12] {
            let mut shown = Shown::default();
            for id in 0..count {
                shown.show(&format!("c{id}"), |_| true);
            }
            let rest = json!({ "agents": ["claude"], "chats": [] });
            let once = || {
                let started = std::time::Instant::now();
                let shared = json!(share(&chats, &shown, true, 0, &rest));
                let size = values(&shared);
                std::hint::black_box(moonframe_providers::from_json(&shared).unwrap());
                (started.elapsed(), size)
            };
            let mut times: Vec<_> = (0..200).map(|_| once()).collect();
            times.sort();
            let whole = shown.ids().len();
            let (p50, size) = times[100];
            let p95 = times[190].0;
            println!("{turns} turns, {whole} whole: p50 {p50:.2?}, p95 {p95:.2?}, {size} values");
        }
    }
}
