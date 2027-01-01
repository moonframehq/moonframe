use super::*;

#[test]
fn agents_are_told_by_their_last_chat() {
    let dir = home();
    let home = dir.path();
    let used = latest(home);
    let files: Vec<_> = used.iter().filter(|agent| **agent != "opencode").collect();
    assert_eq!(files, [&"claude", &"codex", &"copilot", &"gemini", &"pi"]);

    // Claude was not used for months.
    let months = 90 * 24 * 60;
    let claude = ".claude/projects/-notes/claude-1.jsonl";
    let text = fs::read_to_string(home.join(claude)).unwrap();
    write(home, claude, &text, months);
    let used = latest(home);
    let at = |agent| used.iter().position(|one| *one == agent).unwrap();
    assert!(
        at("codex") < at("pi") && at("pi") < at("claude"),
        "{used:?}"
    );
}

#[test]
fn only_chats_the_user_had_count() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    assert!(latest(home).is_empty());
    let codex = |name: &str, cwd: &str, source: &str, minutes_ago| {
        let text = format!(
            r#"{{"type":"session_meta","payload":{{"id":"{name}","cwd":"{cwd}","source":{source}}}}}
{{"type":"response_item","payload":{{"type":"message","role":"user","content":[{{"type":"input_text","text":"Fix it"}}]}}}}
"#
        );
        let path = format!(".codex/sessions/2026/12/23/rollout-{name}.jsonl");
        write(home, &path, &text, minutes_ago);
    };
    codex("script", "/notes", r#""exec""#, 1);
    codex("helper", "/notes", r#"{"subagent":"review"}"#, 2);
    let own = "/home/me/.config/moonframe/profiles/simple/mods/window-1";
    codex("own", own, r#""cli""#, 3);
    assert!(latest(home).is_empty());
    codex("mine", "/notes", r#""cli""#, 4);
    assert_eq!(latest(home), ["codex"]);

    // As many scripts' as are opened do not hide that the agent runs here.
    let roots = apps::roots(home);
    let root = roots.iter().find(|root| root.app.id() == "codex").unwrap();
    let minutes = |at: i64| (chrono::Utc::now().timestamp_millis() - at) / 60_000;
    assert_eq!(crate::latest::last(root, 4).map(minutes), Some(4));
    assert_eq!(crate::latest::last(root, 2).map(minutes), Some(2));
}

#[test]
fn a_claude_chat_had_through_another_app_counts_and_a_sub_agents_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let claude = |lines: &str| {
        write(home, ".claude/projects/-notes/one.jsonl", lines, 1);
        latest(home)
    };
    let line = |side: bool| {
        format!(
            r#"{{"type":"user","isSidechain":{side},"cwd":"/notes","entrypoint":"sdk-cli","message":{{"content":"Fix it"}}}}
"#
        )
    };
    let summary = r#"{"type":"summary","summary":"Old"}
"#;
    assert!(claude(&format!("{summary}{}", line(true))).is_empty());
    // As Sheprd starts it.
    let chat = format!("{summary}{}{}", line(true), line(false));
    assert_eq!(claude(&chat), ["claude"]);
}

/// `cargo test --release -p moonframe-past latest_cost -- --ignored --nocapture`
#[test]
#[ignore = "reads the user's own chats"]
fn latest_cost() {
    let home = std::env::home_dir().unwrap();
    let began = Instant::now();
    let used = latest(&home);
    println!("{used:?} in {:?}", began.elapsed());
}
