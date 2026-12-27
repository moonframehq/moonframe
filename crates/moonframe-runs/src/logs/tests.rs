use {super::*, std::io::Write as _};

const AT: i64 = 1_798_000_000_000;

fn at(second: i64) -> String {
    chrono::DateTime::from_timestamp_millis(AT + second * 1000)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn logs(home: &Path) -> Logs {
    let folder = |name: &str| home.join(name);
    Logs::at(home, folder("claude"), folder("codex"), folder("pi"))
}

fn write(path: &Path, lines: &[String]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, lines.join("\n") + "\n").unwrap();
}

fn user(second: i64, text: &str) -> String {
    let at = at(second);
    format!(
        r#"{{"parentUuid":null,"type":"user","message":{{"role":"user","content":"{text}"}},"timestamp":"{at}","cwd":"/code/app"}}"#
    )
}

fn assistant(second: i64, reason: &str) -> String {
    let at = at(second);
    format!(
        r#"{{"parentUuid":"x","type":"assistant","message":{{"role":"assistant","content":[{{"type":"text","text":"ok"}}],"stop_reason":"{reason}"}},"timestamp":"{at}"}}"#
    )
}

fn seconds(log: &Log) -> Vec<(i64, i64)> {
    let runs = log.session.turns.runs(AT + 3_600_000 * 5);
    runs.iter()
        .map(|(start, end)| ((start - AT) / 1000, (end - AT) / 1000))
        .collect()
}

#[test]
fn claude_turns_and_the_helpers_they_start() {
    let home = tempfile::tempdir().unwrap();
    let project = home.path().join("claude/-code-app");
    write(&project.join("lead.jsonl"), &[
        user(0, "Fix the build"),
        assistant(5, "tool_use"),
        user(60, "the tool answered"),
        assistant(90, "end_turn"),
        r#"{"type":"ai-title","aiTitle":"Build fixes"}"#.to_owned(),
        user(200, "And now?"),
        user(220, "[Request interrupted by user]"),
    ]);
    let helper = project.join("lead/subagents/agent-1.jsonl");
    write(&helper, &[
        user(10, "Look around"),
        assistant(40, "end_turn"),
    ]);
    fs::write(
        helper.with_extension("meta.json"),
        r#"{"description":"Find the cause"}"#,
    )
    .unwrap();
    let mut logs = logs(home.path());
    logs.read(0);
    let find = |id: &str| logs.iter().find(|log| log.session.id == id).unwrap();
    let lead = find("lead");
    assert_eq!(seconds(lead), [(0, 90), (200, 220)]);
    assert_eq!(lead.session.named.as_deref(), Some("Build fixes"));
    assert_eq!(lead.session.typed.as_deref(), Some("Fix the build"));
    assert_eq!(lead.session.cwd, "/code/app");
    let helper = find("lead/agent-1");
    assert_eq!(helper.session.parent.as_deref(), Some("lead"));
    assert_eq!(helper.session.named.as_deref(), Some("Find the cause"));
    assert!(helper.session.closed);
}

#[test]
fn a_log_is_read_on_from_its_last_whole_line() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().join("claude/app/one.jsonl");
    write(&path, &[user(0, "Go")]);
    let mut logs = logs(home.path());
    logs.read(0);
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    let line = assistant(30, "end_turn");
    let (half, rest) = line.split_at(40);
    let later = |file: &fs::File, by: u64| {
        let at = std::time::SystemTime::now() + std::time::Duration::from_secs(by);
        file.set_modified(at).unwrap();
    };
    file.write_all(half.as_bytes()).unwrap();
    later(&file, 5);
    logs.read(0);
    let read = logs.iter().next().unwrap().read;
    file.write_all(format!("{rest}\n").as_bytes()).unwrap();
    later(&file, 10);
    logs.read(0);
    let log = logs.iter().next().unwrap();
    assert_eq!(read, user(0, "Go").len() as u64 + 1);
    assert_eq!(seconds(log), [(0, 30)]);
    // Another in its place starts over.
    write(&path, &[user(7, "New")]);
    later(&fs::File::options().append(true).open(&path).unwrap(), 20);
    logs.read(0);
    let log = logs.iter().next().unwrap();
    assert_eq!(log.session.typed.as_deref(), Some("New"));
}

#[test]
fn codex_says_when_tasks_start_and_end() {
    let home = tempfile::tempdir().unwrap();
    let event = |second: i64, kind: &str| {
        let at = at(second);
        format!(r#"{{"timestamp":"{at}","type":"event_msg","payload":{{"type":"{kind}"}}}}"#)
    };
    let meta = |id: &str, source: &str| {
        let at = at(0);
        format!(
            r#"{{"timestamp":"{at}","type":"session_meta","payload":{{"id":"{id}","cwd":"/code/app","source":{source}}}}}"#
        )
    };
    let day = home.path().join("codex/2026/12/24");
    let said = format!(
        r#"{{"timestamp":"{}","type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"Review it"}}]}}}}"#,
        at(1)
    );
    write(&day.join("rollout-1.jsonl"), &[
        meta("a", r#""cli""#),
        event(1, "task_started"),
        said,
        event(50, "token_count"),
        event(60, "task_complete"),
    ]);
    write(&day.join("rollout-2.jsonl"), &[
        meta(
            "b",
            r#"{"subagent":{"thread_spawn":{"parent_thread_id":"a","depth":1}}}"#,
        ),
        event(10, "task_started"),
        event(20, "turn_aborted"),
    ]);
    write(&day.join("rollout-3.jsonl"), &[
        meta("c", r#""exec""#),
        event(1, "task_started"),
    ]);
    let mut logs = logs(home.path());
    logs.read(0);
    let find = |id: &str| logs.iter().find(|log| log.session.id == id).unwrap();
    assert!(!find("a").session.closed && find("b").session.closed && find("c").session.closed);
    assert_eq!(seconds(find("a")), [(1, 60)]);
    assert_eq!(find("a").session.typed.as_deref(), Some("Review it"));
    assert_eq!(find("b").session.parent.as_deref(), Some("a"));
    assert_eq!(seconds(find("b")), [(10, 20)]);
}

#[test]
fn pi_works_until_it_stops() {
    let home = tempfile::tempdir().unwrap();
    let line = |second: i64, role: &str, stop: &str| {
        let at = at(second);
        format!(
            r#"{{"type":"message","timestamp":"{at}","message":{{"role":"{role}","stopReason":"{stop}","content":"Hi"}}}}"#
        )
    };
    let first = format!(
        r#"{{"type":"session","id":"p","cwd":"/x","timestamp":"{}"}}"#,
        at(0)
    );
    write(&home.path().join("pi/x/1.jsonl"), &[
        first,
        line(1, "user", ""),
        line(5, "assistant", "toolUse"),
        line(6, "toolResult", ""),
        line(9, "assistant", "stop"),
    ]);
    let mut logs = logs(home.path());
    logs.read(0);
    assert_eq!(seconds(logs.iter().next().unwrap()), [(1, 9)]);
}

#[test]
fn an_agent_in_a_worktree_just_made_is_the_makers() {
    let home = tempfile::tempdir().unwrap();
    let made = r#"{\"worktrees\":[{\"host\":\"local\",\"path\":\"/trees/new\",\"linked\":true}]}"#;
    let answer = format!(
        r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","content":"{made}"}}]}},"timestamp":"{}"}}"#,
        at(20)
    );
    let there = |second: i64| user(second, "Your task").replace("/code/app", "/trees/new");
    let folder = home.path().join("claude/app");
    write(&folder.join("lead.jsonl"), &[
        user(0, "Delegate"),
        answer,
        assistant(30, "end_turn"),
    ]);
    write(&folder.join("child.jsonl"), &[
        there(25),
        assistant(90, "end_turn"),
    ]);
    write(&folder.join("later.jsonl"), &[
        there(4000),
        assistant(4090, "end_turn"),
    ]);
    let mut logs = logs(home.path());
    logs.read(0);
    let board = crate::board::write(&logs, &crate::peers::tests::none(), AT + 5_000_000, 1);
    let board: serde_json::Value = serde_json::from_str(&board.text).unwrap();
    let agents = board["agents"].as_array().unwrap();
    let parent = |id: &str| {
        let found = agents.iter().find(|agent| agent["id"] == id).unwrap();
        found.get("parent").cloned()
    };
    assert_eq!(parent("past:claude:child"), Some("past:claude:lead".into()));
    assert_eq!(parent("past:claude:later"), None);
    let links = board["links"].as_array().unwrap();
    assert_eq!(links.len(), 2);
}

/// Your own logs, by numbers alone:
/// cargo test --release -p moonframe-runs own_logs -- --ignored --nocapture
#[test]
#[ignore = "a measurement of this computer's own logs"]
fn own_logs() {
    let mut logs = Logs::new(&env::home_dir().unwrap());
    let now = std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let from = now - 7 * 86_400_000;
    for pass in ["first", "again"] {
        let start = std::time::Instant::now();
        logs.read(from);
        let read = start.elapsed();
        let start = std::time::Instant::now();
        let made = crate::board::write(&logs, &crate::peers::tests::none(), now, 7);
        println!("{pass}: read {read:.2?}, written {:.2?}", start.elapsed());
        let board: serde_json::Value = serde_json::from_str(&made.text).unwrap();
        let agents = board["agents"].as_array().unwrap();
        let runs: usize = agents
            .iter()
            .map(|a| a["runs"].as_array().unwrap().len())
            .sum();
        let kin = agents
            .iter()
            .filter(|agent| agent.get("parent").is_some())
            .count();
        let projects: std::collections::BTreeSet<&str> = agents
            .iter()
            .filter_map(|a| a["project"].as_str())
            .collect();
        println!(
            "  {} sessions, {runs} runs, {kin} with a parent, {} links, {} projects, {} KB, working {}",
            made.sessions,
            board["links"].as_array().unwrap().len(),
            projects.len(),
            made.text.len() / 1024,
            made.working,
        );
    }
}
