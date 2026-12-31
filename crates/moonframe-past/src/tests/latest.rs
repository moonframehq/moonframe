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
fn a_claude_script_does_not_count_and_an_app_that_talks_to_it_does() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let claude = |name: &str, entry: &str| {
        let text = format!(
            r#"{{"type":"summary","summary":"Old"}}
{{"type":"user","isSidechain":true,"cwd":"/notes","entrypoint":"cli","message":{{"content":"Look"}}}}
{{"type":"user","cwd":"/notes","entrypoint":"{entry}","message":{{"content":"Fix it"}}}}
"#
        );
        write(
            home,
            &format!(".claude/projects/-notes/{name}.jsonl"),
            &text,
            1,
        );
    };
    claude("script", "sdk-cli");
    assert!(latest(home).is_empty());
    claude("app", "sdk-ts");
    assert_eq!(latest(home), ["claude"]);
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
