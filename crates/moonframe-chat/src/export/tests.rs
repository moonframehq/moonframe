use {
    super::{Files, Source, clean, file_name, pages, session},
    herdr_chat_protocol::Transcript,
    serde_json::json,
    std::{io::Read as _, path::Path},
};

fn transcript(entries: serde_json::Value) -> Transcript {
    let mut whole = serde_json::to_value(Transcript::new("Claude")).unwrap();
    whole["entries"] = entries;
    serde_json::from_value(whole).unwrap()
}

fn read(zip: &Path) -> Vec<(String, String)> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(zip).unwrap()).unwrap();
    (0..zip.len())
        .map(|at| {
            let mut file = zip.by_index(at).unwrap();
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes).unwrap();
            (
                file.name().unwrap().into_owned(),
                String::from_utf8_lossy(&bytes).into_owned(),
            )
        })
        .collect()
}

#[test]
fn a_chat_is_exported_with_its_note_tools_pictures_and_files() {
    let dir = tempfile::tempdir().unwrap();
    let sent = dir.path().join("plan.txt");
    std::fs::write(&sent, "the plan").unwrap();
    let source = Source {
        agent: "codex".to_owned(),
        cwd: dir.path().to_owned(),
        created: 5,
        session: None,
        transcript: Some(transcript(json!([
            { "id": 1, "kind": { "type": "user", "files": 1,
                "text": format!("{}\n\u{1f4ce} {}", moonframe_chat_view::frame("Be kind", "Run it"), sent.display()) } },
            { "id": 2, "kind": { "type": "tool", "call_id": "c", "title": "`cargo run`",
                "kind": "execute", "status": "failed",
                "content": [{ "type": "text", "text": "no such ```file```" }] } },
            { "id": 3, "kind": { "type": "image", "author": "user",
                "image": { "data": "aGVsbG8=", "mime_type": "image/png" } } },
        ]))),
        title: "Run it".to_owned(),
        note: "A Run button".to_owned(),
    };
    let to = dir.path().join("out/chat.zip");
    source.write(&to).unwrap();
    let files = read(&to);
    let file = |name: &str| {
        &files
            .iter()
            .find(|(found, _)| found == name)
            .unwrap_or_else(|| panic!("no {name}"))
            .1
    };
    assert!(file("README.md").starts_with("# Run it\n"));
    assert!(file("README.md").contains("A Run button"));
    assert!(file("README.md").contains("`attachments/1-plan.txt`"));
    assert_eq!(file("brief.md"), "Be kind");
    let chat = file("chat.md");
    assert!(chat.contains("Run it") && !chat.contains("Be kind"));
    assert!(chat.contains("execute, failed") && chat.contains("````\nno such ```file```\n````"));
    assert_eq!(file("images/1.png"), "hello");
    assert!(file("transcript.json").contains("images/1.png"));
    assert_eq!(file("attachments/1-plan.txt"), "the plan");
    // Not a window's folder, so nothing else in it is taken.
    assert!(!files.iter().any(|(name, _)| name.starts_with("window/")));
    assert!(!to.with_extension("zip.partial").exists());
}

#[test]
fn a_chat_with_nothing_left_of_it_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let source = Source {
        agent: "codex".to_owned(),
        cwd: dir.path().to_owned(),
        created: 0,
        session: None,
        transcript: None,
        title: String::new(),
        note: String::new(),
    };
    let to = dir.path().join("chat.zip");
    assert!(source.write(&to).unwrap_err().contains("resume"));
    assert!(!to.exists());
}

#[cfg(unix)]
#[test]
fn a_windows_folder_goes_without_hidden_files_and_links() {
    let dir = tempfile::tempdir().unwrap();
    let window = dir.path().join("window-1");
    std::fs::create_dir_all(window.join("parts")).unwrap();
    std::fs::write(window.join("main.luau"), "return mod {}").unwrap();
    std::fs::write(window.join("parts/row.luau"), "").unwrap();
    std::fs::write(window.join(".env"), "TOKEN=1").unwrap();
    std::fs::write(dir.path().join("secret"), "s").unwrap();
    std::os::unix::fs::symlink(dir.path(), window.join("up")).unwrap();
    std::os::unix::fs::symlink(dir.path().join("secret"), window.join("one")).unwrap();
    let mut files = Files::default();
    files.folder("window", &window);
    let names: Vec<&str> = files.kept.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["window/main.luau", "window/parts/row.luau"]);
}

#[test]
fn claudes_record_keeps_the_conversation_and_not_the_account() {
    let record = [
        json!({ "type": "attachment", "attachment": { "userEmail": "me@example.com" } }),
        json!({ "type": "user", "timestamp": "t", "cwd": "/x", "message": { "role": "user",
            "content": moonframe_chat_view::frame("Be kind", "Hi") } }),
        json!({ "type": "assistant", "message": { "model": "m", "content": [
            { "type": "thinking", "thinking": "hm", "signature": "zzz" },
            { "type": "tool_use", "name": "Bash", "input": { "command": "ls" } } ] } }),
        json!({ "type": "user", "message": { "content": [
            { "type": "tool_result", "content": "a.txt" }] } }),
    ]
    .map(|line| line.to_string())
    .join("\n");
    let kept = session::conversation(&record);
    assert_eq!(kept.lines().count(), 3);
    for there in ["\"ls\"", "a.txt", "hm"] {
        assert!(kept.contains(there), "{there}");
    }
    for gone in ["me@example.com", "zzz"] {
        assert!(!kept.contains(gone), "{gone}");
    }
    assert_eq!(session::brief(&kept).as_deref(), Some("Be kind"));
    assert_eq!(session::claude("../../etc/passwd"), None);
}

#[test]
fn the_home_folder_and_keys_are_hidden() {
    let home = Some(Path::new("/Users/someone"));
    let clean = |text: &str| clean::text(text, home);
    assert_eq!(
        clean("/Users/someone/code and \"/Users/someone\", not /Users/someone-else"),
        "~/code and \"~\", not /Users/someone-else"
    );
    // Made up as it runs, so nothing here reads as a real key.
    let key = format!("ghp_{}", "a1".repeat(18));
    assert_eq!(clean(&format!("\\n{key}\"")), "\\nghp_[hidden]\"");
    assert_eq!(
        clean("keys start with ghp_ there"),
        "keys start with ghp_ there"
    );
    let (dashes, kind) = ("-----", "PRIVATE KEY");
    let file = format!("a {dashes}BEGIN {kind}{dashes}\nabc\n{dashes}END {kind}{dashes} b");
    assert_eq!(
        clean(&file),
        format!("a {dashes}BEGIN {kind}{dashes}[hidden]{dashes}END {kind}{dashes} b")
    );
}

#[test]
fn a_waiting_question_is_in_the_page() {
    let mut chat = transcript(json!([]));
    chat.permissions = serde_json::from_value(json!([
        { "id": 1, "title": "Run ls", "options": [] }
    ]))
    .unwrap();
    assert!(pages::chat(&chat).contains("Waiting for the user: Run ls"));
}

#[test]
fn a_shared_file_is_named_after_its_chat() {
    assert_eq!(file_name("Plan: a trip/../x…"), "Plan a trip x.zip");
    assert_eq!(file_name("../.."), "Chat.zip");
    assert!(file_name(&"é".repeat(500)).chars().count() < 70);
}
