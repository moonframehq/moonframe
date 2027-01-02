use {
    super::*,
    moonframe_providers::{Event, to_json},
    std::sync::{Arc, mpsc},
};

fn folders(root: &Path) -> Folders {
    Folders {
        home: Some(root.join("home")),
        user: Some(root.join("profile")),
        lock: Some(root.join("state/lock")),
        ..Folders::default()
    }
}

#[test]
fn discovers_local_skills_and_goose_specialists_without_disclosing_bodies() {
    let dir = tempfile::tempdir().unwrap();
    let skill = dir.path().join("home/.agents/skills/deploy");
    fs::create_dir_all(&skill).unwrap();
    fs::write(
        skill.join("SKILL.md"),
        "---\r\nname: Ship\r\ndescription: >-\r\n  Prepare a\r\n  release\r\n---\r\nprivate",
    )
    .unwrap();
    let agents = dir.path().join("home/.agents/agents");
    fs::create_dir_all(&agents).unwrap();
    fs::write(
        agents.join("review.md"),
        "---\nname: Reviewer\nmodel: m\n---\nRead the code.",
    )
    .unwrap();
    let folders = folders(dir.path());
    let list = folders.request(&json!({"library":"list"})).unwrap();
    assert!(!list.to_string().contains("private"));
    assert_eq!(list["items"][0]["model"], "m");
    assert_eq!(list["items"][1]["description"], "Prepare a release");
    let mut skill = list["items"][1].clone();
    skill["library"] = json!("read");
    assert_eq!(folders.request(&skill).unwrap()["item"]["body"], "private");
    skill["library"] = json!("delete");
    assert!(folders.request(&skill).is_err());
}

#[test]
fn edits_check_revision_and_preserve_the_optional_model() {
    let dir = tempfile::tempdir().unwrap();
    let folders = folders(dir.path());
    let mut save = json!({"library":"save","source":"Simple","key":"writer","name":"Writer: \"Ink\"","agent":"codex","model":"example","body":"Identify confusing prose."});
    folders.request(&save).unwrap();
    assert!(folders.request(&save).is_err());
    let read = json!({"library":"read","source":"Simple","key":"writer"});
    let original = folders.request(&read).unwrap()["item"].clone();
    for key in ["agent", "model", "body", "name"] {
        assert_eq!(original[key], save[key]);
    }
    save["revision"] = original["revision"].clone();
    save["body"] = json!("Write a book.");
    folders.request(&save).unwrap();
    save["library"] = json!("delete");
    assert!(folders.request(&save).is_err());
    save["revision"] = folders.request(&read).unwrap()["item"]["revision"].clone();
    folders.request(&save).unwrap();
    assert!(folders.request(&read).is_err());
}

#[test]
fn only_the_guarded_composer_receives_the_inventory() {
    let dir = tempfile::tempdir().unwrap();
    let folders = folders(dir.path());
    let (tx, rx) = mpsc::channel();
    let host = Handle::new(
        "agent_skill",
        dir.path(),
        from_json(&json!({"components":["shell/agent-chat/specialist-library"]})).unwrap(),
        Arc::new(move |event| tx.send(event).unwrap()),
    );
    let request = json!({"library":"list","ticket":"mine"});
    for from in [
        "shell",
        "shell#other/agent-chat#talk-1/specialist-library#library-1",
        "window-3/agent-chat#talk-1/specialist-library#library-1",
    ] {
        // The writers check rejects a mounted shell even before component matching.
        let writers = ["shell"].into_iter().collect::<moonframe_providers::Mods>();
        if writers.allows(from) {
            folders.library(&host, from, &request);
        }
    }
    assert!(rx.try_recv().is_err());
    let from = "shell/agent-chat#talk-1/specialist-library#library-1";
    folders.library(&host, from, &request);
    assert!(
        matches!(rx.try_recv().unwrap(),Event::Sent { to, msg, .. } if to==from && to_json(&msg)["ticket"]=="mine")
    );
}

#[test]
fn refuses_traversal_and_oversize_files() {
    let dir = tempfile::tempdir().unwrap();
    let source = Source {
        label: LOCAL,
        root: dir.path().to_owned(),
        skill: false,
    };
    for bad in [
        "../secrets",
        "foo/bar",
        "..\\outside",
        ".hidden",
        "/etc/passwd",
        "x:secret",
    ] {
        assert!(source.file(bad).is_none());
    }
    let path = dir.path().join("huge.md");
    fs::write(&path, vec![b'a'; LIMIT as usize + 1]).unwrap();
    assert!(read(&path).is_none());
}

#[cfg(unix)]
#[test]
fn skips_symlinks_including_a_replaced_profile_folder() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let folders = folders(dir.path());
    let home = dir.path().join("home/.agents/skills");
    fs::create_dir_all(&home).unwrap();
    fs::write(dir.path().join("SKILL.md"), "private").unwrap();
    symlink(dir.path(), home.join("linked")).unwrap();
    fs::create_dir(dir.path().join("profile")).unwrap();
    symlink(dir.path(), dir.path().join("profile/specialists")).unwrap();
    assert_eq!(
        folders.request(&json!({"library":"list"})).unwrap()["items"],
        json!([])
    );
    assert!(
        folders
            .request(
                &json!({"library":"save","key":"writer","source":"Simple","name":"a","body":"b"})
            )
            .is_err()
    );
    assert!(!dir.path().join("writer.md").exists());
}
