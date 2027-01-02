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
        there: false,
        created: 5,
        session: None,
        transcript: Some(transcript(json!([
            { "id": 1, "kind": { "type": "user", "files": 2, "note": "recalled",
                "text": format!("{}\n\u{1f4ce} {}\n\u{1f4ce} ~/notes.txt", moonframe_chat_view::frame("Be kind", "Run it"), sent.display()) } },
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
    assert!(file("README.md").contains("attachments/2-notes.txt (its folder is not known)"));
    assert_eq!(file("brief.md"), "Be kind");
    let chat = file("chat.md");
    assert!(chat.contains("Run it") && !chat.contains("Be kind"));
    assert!(chat.contains("execute, failed") && chat.contains("````\nno such ```file```\n````"));
    assert_eq!(file("images/1.png"), "hello");
    assert!(file("transcript.json").contains("images/1.png"));
    assert!(!file("transcript.json").contains("recalled"));
    assert_eq!(file("attachments/1-plan.txt"), "the plan");
    // Not a window's folder, so nothing else in it is taken.
    assert!(!files.iter().any(|(name, _)| name.starts_with("window/")));
    // Nothing half written is left beside it.
    assert_eq!(std::fs::read_dir(to.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn a_chat_with_nothing_left_of_it_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let source = Source {
        agent: "codex".to_owned(),
        cwd: dir.path().to_owned(),
        there: false,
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
    std::fs::write(window.join("APP.md"), "private requirements").unwrap();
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
            { "type": "tool_result", "tool_use_id": "u", "content": [
                { "type": "text", "text": "a.txt<system-reminder>my rules</system-reminder> b.txt" },
                { "type": "image", "source": { "data": "pixels" } } ] },
            { "type": "text", "text": "<sheprd sum=\"1\">recalled</sheprd>" },
            { "type": "text", "text": "<system-reminder>never ended" },
            { "type": "novelty", "secret": "new field" } ] } }),
        json!({ "type": "user", "isMeta": true, "message": { "content": "a skill of mine" } }),
    ]
    .map(|line| line.to_string())
    .join("\n");
    let kept = session::conversation(&record, None);
    assert_eq!(kept.lines().count(), 3);
    for there in ["\"ls\"", "a.txt b.txt", "hm"] {
        assert!(kept.contains(there), "{there}");
    }
    for gone in [
        "me@example.com",
        "zzz",
        "my rules",
        "recalled",
        "never ended",
        "pixels",
        "new field",
        "a skill of mine",
    ] {
        assert!(!kept.contains(gone), "{gone}");
    }
    assert_eq!(session::brief(&kept).as_deref(), Some("Be kind"));
    assert_eq!(session::claude("../../etc/passwd", None), None);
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
}

/// The first or last line of a key's file, made here so that no key's is in
/// this one.
fn line(edge: &str, kind: &str) -> String {
    format!("-----{edge} {kind}-----")
}

#[test]
fn private_keys_are_hidden_whole_or_cut_short() {
    let clean = |text: &str| clean::text(text, None);
    for kind in ["PRIVATE KEY", "RSA PRIVATE KEY", "PGP PRIVATE KEY BLOCK"] {
        let (begin, end) = (line("BEGIN", kind), line("END", kind));
        // Whatever is in it: quotes, tags, and escapes of escapes.
        for inside in ["\nabc\nd+/=\n", "\"abc\"\n'<b>`", r"\\nabc\\\\ndef\n"] {
            assert_eq!(
                clean(&format!("a {begin}{inside}{end} b")),
                format!("a {begin}[hidden]{end} b")
            );
        }
        assert_eq!(
            clean(&format!("a {begin}\nabc\"d")),
            format!("a {begin}[hidden]")
        );
        assert_eq!(clean(&format!("abc\n{end} b")), format!("[hidden]{end} b"));
        // Dashes before it that only look like the start of one.
        let decoy = format!("-----BEGIN it says {begin}\nabc\n{end}");
        assert!(!clean(&decoy).contains("abc"));
        let two = format!("{begin}\nabc\n{end} and {begin}\nabc");
        assert!(!clean(&two).contains("abc") && clean(&two).contains(" and "));
    }
    let public = format!("{}\nabc\n", line("BEGIN", "PUBLIC KEY"));
    assert_eq!(clean(&public), public);
}

#[test]
fn each_text_is_cleaned_by_itself() {
    let cut = format!("{}\nabc", line("BEGIN", "PRIVATE KEY"));
    let nested = json!({ "key": format!("{cut}\n{}", line("END", "PRIVATE KEY")) }).to_string();
    let source = Source {
        agent: "codex".to_owned(),
        cwd: "/nowhere".into(),
        there: false,
        created: 0,
        session: None,
        transcript: Some(transcript(json!([
            { "id": 1, "kind": { "type": "tool", "call_id": "c", "title": "`head key`",
                "content": [{ "type": "text", "text": cut }, { "type": "text", "text": nested }] } },
            { "id": 2, "kind": { "type": "agent",
                "text": "All good <system-reminder>my rules</system-reminder>here" } },
        ]))),
        title: String::new(),
        note: String::new(),
    };
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("chat.zip");
    source.write(&to).unwrap();
    for (name, text) in read(&to) {
        assert!(
            !text.contains("abc") && !text.contains("my rules"),
            "{name}"
        );
        // What comes after a key that was cut short is still there.
        if name != "README.md" {
            assert!(text.contains("All good here"), "{name}");
        }
        if name == "transcript.json" {
            serde_json::from_str::<Transcript>(&text).unwrap();
        }
    }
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
    assert_eq!(file_name("Plan: a trip/../x…"), "Plan a trip x (debug).zip");
    assert_eq!(file_name("../.."), "Chat (debug).zip");
    assert!(file_name(&"é".repeat(500)).chars().count() < 80);
}

#[test]
fn exports_to_one_file_at_once_leave_it_whole() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("chat.zip");
    std::thread::scope(|scope| {
        for at in 0..8 {
            let to = &to;
            scope.spawn(move || {
                let mut files = Files::default();
                files.add("chat.md", format!("{at}").repeat(200_000));
                files.zip(to).unwrap();
            });
        }
    });
    assert_eq!(read(&to)[0].1.len(), 200_000);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}
