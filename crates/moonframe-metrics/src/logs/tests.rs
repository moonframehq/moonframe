use {super::*, crate::chats::Chat, std::io::Write as _, tempfile::TempDir};

const SESSION: &str = "0a1b2c3d-0000-4000-8000-000000000001";

fn chat(agent: &str, since: i64) -> Chat {
    Chat {
        agent: agent.to_owned(),
        session: SESSION.to_owned(),
        since,
    }
}

fn logs(root: &TempDir) -> Logs {
    let at = |name: &str| root.path().join(name);
    Logs::at(vec![
        (Agent::Claude, at("claude")),
        (Agent::Codex, at("codex")),
        (Agent::Pi, at("pi")),
    ])
}

fn write(root: &TempDir, path: &str, lines: &[&str]) {
    let path = root.path().join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    for line in lines {
        writeln!(file, "{line}").unwrap();
    }
}

fn at(text: &str) -> i64 {
    time(text).unwrap()
}

fn user(at: &str, text: &str) -> String {
    format!(
        r#"{{"type":"user","timestamp":"{at}","message":{{"role":"user","content":"{text}"}}}}"#
    )
}

fn reply(at: &str, id: &str, stop: &str) -> String {
    format!(
        r#"{{"type":"assistant","timestamp":"{at}","message":{{"id":"{id}","model":"claude-opus-5-5","stop_reason":"{stop}","content":[],"usage":{{"input_tokens":10,"output_tokens":5,"cache_creation_input_tokens":30,"cache_read_input_tokens":100,"cache_creation":{{"ephemeral_5m_input_tokens":20,"ephemeral_1h_input_tokens":10}}}}}}}}"#
    )
}

#[test]
fn claude_replies_count_once_and_only_prompts_begin_turns() {
    let root = tempfile::tempdir().unwrap();
    let own = format!("claude/-tmp/{SESSION}.jsonl");
    write(&root, &own, &[
        &user("2026-12-01T10:00:00Z", "Fix the leak"),
        // One reply in two parts, then the tool's answer and the last reply.
        &reply("2026-12-01T10:00:02Z", "a", "tool_use"),
        &reply("2026-12-01T10:00:03Z", "a", "tool_use"),
        r#"{"type":"user","timestamp":"2026-12-01T10:00:04Z","message":{"content":[{"type":"tool_result","content":"ok"}]}}"#,
        // What it thought, then what it said: both say the turn ends.
        &reply("2026-12-01T10:00:07Z", "b", "end_turn"),
        &reply("2026-12-01T10:00:09Z", "b", "end_turn"),
        r#"{"type":"user","isMeta":true,"timestamp":"2026-12-01T10:00:10Z","message":{"content":"a note"}}"#,
        &user("2026-12-01T10:01:00Z", "Go on"),
        &user("2026-12-01T10:01:05Z", "[Request interrupted by user]"),
        &reply("2026-12-01T10:01:06Z", "c", "end_turn").replace("claude-opus-5-5", "<synthetic>"),
    ]);
    let helper = format!("claude/-tmp/{SESSION}/subagents/agent-1.jsonl");
    write(&root, &helper, &[
        &user("2026-12-01T10:00:03Z", "Look for it"),
        &reply("2026-12-01T10:00:04Z", "d", "end_turn"),
    ]);
    // Another app's session is left alone.
    write(&root, "claude/-tmp/other.jsonl", &[&reply(
        "2026-12-01T10:00:04Z",
        "e",
        "end_turn",
    )]);

    let mut logs = logs(&root);
    logs.read(&[chat("claude", 0), chat("gemini", 0)], 0);
    let ids: HashSet<_> = logs
        .iter()
        .flat_map(Log::replies)
        .map(|r| r.id.clone())
        .collect();
    let expected = ["a", "b", "d"].map(|id| Some(id.into()));
    assert_eq!(ids, HashSet::from(expected));
    let replies = logs.iter().flat_map(Log::replies);
    assert_eq!(replies.map(|r| r.tokens.processed()).sum::<i64>(), 3 * 145);
    let turns: Vec<Turn> = logs.iter().flat_map(Log::turns).copied().collect();
    assert_eq!(turns, [
        Turn {
            at: at("2026-12-01T10:00:00Z"),
            took: Some(9_000)
        },
        Turn {
            at: at("2026-12-01T10:01:00Z"),
            took: None
        },
    ]);

    // Only what was added is read, and a line is waited for until it is whole.
    let length = logs.logs[&root.path().join(&own)].read;
    let mut file = fs::OpenOptions::new()
        .append(true)
        .open(root.path().join(&own))
        .unwrap();
    let more = reply("2026-12-01T10:02:00Z", "f", "end_turn");
    let (first, rest) = more.split_at(60);
    write!(file, "{first}").unwrap();
    logs.read(&[chat("claude", 0)], 0);
    assert_eq!(logs.logs[&root.path().join(&own)].read, length);
    writeln!(file, "{rest}").unwrap();
    logs.read(&[chat("claude", 0)], 0);
    assert_eq!(logs.iter().flat_map(Log::replies).count(), 4);
}

#[test]
fn what_a_chat_did_before_the_app_had_it_is_left_out() {
    let root = tempfile::tempdir().unwrap();
    write(&root, &format!("claude/-tmp/{SESSION}.jsonl"), &[
        &user("2026-12-01T10:00:00Z", "Elsewhere"),
        &reply("2026-12-01T10:00:02Z", "a", "end_turn"),
        &user("2026-12-02T10:00:00Z", "Here"),
        &reply("2026-12-02T10:00:02Z", "b", "end_turn"),
    ]);
    let mut logs = logs(&root);
    logs.read(&[chat("claude", at("2026-12-02T00:00:00Z"))], 0);
    assert_eq!(logs.iter().flat_map(Log::replies).count(), 1);
    assert_eq!(logs.iter().flat_map(Log::turns).count(), 1);
}

#[test]
fn codex_says_all_it_used_so_far() {
    let root = tempfile::tempdir().unwrap();
    let total = |at: &str, input: i64, cached: i64, output: i64| {
        format!(
            r#"{{"timestamp":"{at}","type":"event_msg","payload":{{"type":"token_count","info":{{"total_token_usage":{{"input_tokens":{input},"cached_input_tokens":{cached},"output_tokens":{output}}}}}}}}}"#
        )
    };
    let path = format!("codex/2026/12/01/rollout-2026-12-01T10-00-00-{SESSION}.jsonl");
    write(&root, &path, &[
        r#"{"timestamp":"2026-12-01T10:00:00Z","type":"event_msg","payload":{"type":"task_started"}}"#,
        r#"{"timestamp":"2026-12-01T10:00:00Z","type":"turn_context","payload":{"model":"gpt-5.5"}}"#,
        &total("2026-12-01T10:00:05Z", 100, 40, 10),
        // Said again with nothing new, then more, then begun again.
        &total("2026-12-01T10:00:06Z", 100, 40, 10),
        &total("2026-12-01T10:00:07Z", 250, 140, 15),
        r#"{"timestamp":"2026-12-01T10:00:08Z","type":"event_msg","payload":{"type":"task_complete"}}"#,
        &total("2026-12-01T10:00:09Z", 30, 0, 1),
    ]);
    let mut logs = logs(&root);
    logs.read(&[chat("codex", 0)], 0);
    let log = logs.iter().next().unwrap();
    let used: Vec<_> = (log.replies())
        .map(|r| (r.tokens.input, r.tokens.cache_read, r.tokens.output))
        .collect();
    assert_eq!(used, [(60, 40, 10), (50, 100, 5), (30, 0, 1)]);
    assert!(log.replies().all(|reply| &*reply.model == "gpt-5.5"));
    assert_eq!(log.turns().next().unwrap().took, Some(8_000));
}

#[test]
fn pi_counts_each_reply() {
    let root = tempfile::tempdir().unwrap();
    write(
        &root,
        &format!("pi/--tmp--/2026-12-01T10-00-00_{SESSION}.jsonl"),
        &[
            r#"{"type":"message","timestamp":"2026-12-01T10:00:00Z","message":{"role":"user","content":"Hi"}}"#,
            r#"{"type":"message","timestamp":"2026-12-01T10:00:04Z","message":{"role":"assistant","model":"gpt-5.5","stopReason":"stop","usage":{"input":7,"output":3,"cacheRead":20,"cacheWrite":1}}}"#,
        ],
    );
    let mut logs = logs(&root);
    logs.read(&[chat("pi", 0)], 0);
    let log = logs.iter().next().unwrap();
    assert_eq!(log.replies().next().unwrap().tokens.processed(), 31);
    assert_eq!(log.turns().next().unwrap().took, Some(4_000));
}

#[test]
fn logs_are_found_where_the_user_had_the_agent_keep_them() {
    let root = tempfile::tempdir().unwrap();
    write(
        &root,
        &format!("work/own/projects/-tmp/{SESSION}.jsonl"),
        &[&reply("2026-12-01T10:00:02Z", "a", "end_turn")],
    );
    let mut logs = logs(&root);
    logs.read(&[chat("claude", 0)], 0);
    assert_eq!(logs.iter().count(), 0);
    let set = [("OTHER", "x"), ("CLAUDE_CONFIG_DIR", "own")];
    let set = set.map(|(name, value)| (name.to_owned(), value.to_owned()));
    let usual = logs.roots.len();
    // Another agent's variable says nothing of Codex, and once is enough.
    for agent in ["codex", "claude", "claude", "gemini"] {
        logs.also(agent, &root.path().join("work"), &set);
    }
    assert_eq!(logs.roots.len(), usual + 1);
    logs.read(&[chat("claude", 0)], 0);
    assert_eq!(logs.iter().flat_map(Log::replies).count(), 1);
}

/// Sixty sessions of 2,000 replies, each beside a tool's answer of 4 KB, as
/// most of a real log is.
#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-metrics reading_logs -- --ignored --nocapture"]
fn reading_logs() {
    let root = tempfile::tempdir().unwrap();
    let answer = format!(
        r#"{{"type":"user","timestamp":"2026-12-01T10:00:04Z","message":{{"content":[{{"type":"tool_result","content":"{}"}}]}}}}"#,
        "x".repeat(4096)
    );
    let session = |index: usize| format!("{index:08}-0000-4000-8000-000000000001");
    let path = |index: usize| format!("claude/-tmp/{}.jsonl", session(index));
    let chats: Vec<Chat> = (0..60)
        .map(|index| Chat {
            session: session(index),
            ..chat("claude", 0)
        })
        .collect();
    for index in 0..chats.len() {
        let mut lines = vec![user("2026-12-01T10:00:00Z", "Go")];
        for at in 0..2000 {
            let id = format!("{index}-{at}");
            lines.push(reply("2026-12-01T10:00:02Z", &id, "tool_use"));
            lines.push(answer.clone());
        }
        write(&root, &path(index), &[&lines.join("\n")]);
    }
    let size: u64 = (0..chats.len())
        .map(|index| fs::metadata(root.path().join(path(index))).unwrap().len())
        .sum();
    let time = |logs: &mut Logs| {
        let start = std::time::Instant::now();
        logs.read(&chats, 0);
        start.elapsed()
    };
    let median = |mut times: Vec<std::time::Duration>| {
        times.sort();
        times[times.len() / 2]
    };
    let first = median((0..5).map(|_| time(&mut logs(&root))).collect());
    let mut open = logs(&root);
    time(&mut open);
    assert_eq!(open.iter().flat_map(Log::replies).count(), 120_000);
    let again = median((0..21).map(|_| time(&mut open)).collect());
    let more = median(
        (0..21)
            .map(|at| {
                let line = reply("2026-12-01T10:00:09Z", &format!("more-{at}"), "end_turn");
                write(&root, &path(0), &[&line]);
                time(&mut open)
            })
            .collect(),
    );
    println!(
        "{} MB of logs: first {first:.2?}, unchanged {again:.2?}, one line more {more:.2?}",
        size / 1_000_000
    );
}
