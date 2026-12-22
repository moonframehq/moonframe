//! What a run's review must keep: every run reachable, a long diff shown
//! whole before it is accepted, a failed accept retried, and a run whose
//! commit was made before the app quit.

use {
    super::{DAY, PAGE, head_message, lint_writing, start, wiki, write},
    crate::provider::tests::{ask, view},
    serde_json::{Value, json},
    std::fs,
};

fn ids(record: &Value) -> Vec<Value> {
    record["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].clone())
        .collect()
}

#[test]
fn a_second_answer_to_the_same_question_is_listed_by_its_own_name() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    for answer in ["Two lenses.", "One to view, one to shoot."] {
        let filed = wiki(
            &mut provider,
            &host,
            &seen,
            json!({ "file_back": { "question": "What is a TLR?", "answer": answer } }),
        );
        assert_eq!(filed["ok"], true, "{filed}");
    }
    let index = fs::read_to_string(root.join("index.md")).unwrap();
    assert!(
        index.contains("- [[What is a TLR]]: Two lenses."),
        "{index}"
    );
    assert!(
        index.contains("- [[What is a TLR 2]]: One to view, one to shoot."),
        "{index}"
    );
}

#[test]
fn a_page_the_run_writes_cannot_be_saved_or_renamed_meanwhile() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    write(&root, "wiki/Rollei.md", PAGE);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "wiki" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    let vault = provider.vault.as_ref().unwrap();
    let saved = vault.write("wiki/Rollei.md", "# Mine now\n", None, "t");
    assert!(matches!(saved, Err(crate::Error::Locked(_))), "{saved:?}");
    assert!(vault.rename("notes/Welcome.md", "notes/Hello.md").is_err());
    // A person's own pages stay theirs to save.
    vault.write("notes/Mine.md", "# Mine\n", None, "t").unwrap();
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    assert_eq!(finished["ok"], true, "{finished}");
    let vault = provider.vault.as_ref().unwrap();
    vault
        .write("wiki/Rollei.md", "# Mine now\n", None, "t")
        .unwrap();
}

#[test]
fn a_page_the_agent_deleted_and_may_not_comes_back_and_is_shown() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "---\nowner: human\n---\n# Mine\n\nMy own words.\n";
    write(&root, "wiki/Mine.md", mine);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "query", "title": "Anything?" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    fs::remove_file(root.join("wiki/Mine.md")).unwrap();
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    assert_eq!(fs::read_to_string(root.join("wiki/Mine.md")).unwrap(), mine);
    let record = &finished["record"];
    assert_eq!(record["status"], "review", "{finished}");
    let warnings = record["warnings"].to_string();
    assert!(
        warnings.contains("the agent deleted it; put back"),
        "{warnings}"
    );
    assert!(!warnings.contains("kept as a proposal"), "{warnings}");
}

#[test]
fn a_failed_accept_waits_to_be_tried_again() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "wiki" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    let drafts = begun["drafts"].as_str().unwrap().to_string();
    write(
        &root,
        &format!("{drafts}/notes/New.md"),
        "# New\n\nDrafted.\n",
    );
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let reviewed = ids(&finished["record"]);

    // The person made a page of that name meanwhile.
    write(&root, "notes/New.md", "# New\n\nMine.\n");
    let first = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": run, "reviewed": reviewed }),
    );
    assert_eq!(first["record"]["status"], "review", "{first}");
    assert!(first["warnings"].to_string().contains("accept again"));

    fs::remove_file(root.join("notes/New.md")).unwrap();
    let second = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": run, "reviewed": reviewed }),
    );
    assert_eq!(second["record"]["status"], "accepted", "{second}");
    assert!(
        fs::read_to_string(root.join("notes/New.md"))
            .unwrap()
            .ends_with("# New\n\nDrafted.\n")
    );
}

#[test]
fn undo_after_an_outside_edit_keeps_the_edit() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    write(
        &root,
        "notes/Cameras.md",
        "# Cameras\n\nRollei.\n\nLeica.\n",
    );
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "wiki" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    let drafts = begun["drafts"].as_str().unwrap().to_string();
    write(
        &root,
        &format!("{drafts}/notes/Cameras.md"),
        "# Cameras\n\nRollei, see [[Rollei]].\n\nLeica.\n",
    );
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let reviewed = ids(&finished["record"]);
    // Edited in another app, not yet swept, as the person accepts.
    write(
        &root,
        "notes/Cameras.md",
        "# Cameras\n\nRollei.\n\nLeica, and Nikon.\n",
    );
    let accepted = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": run, "reviewed": reviewed }),
    );
    assert_eq!(accepted["record"]["status"], "accepted", "{accepted}");
    let undone = wiki(&mut provider, &host, &seen, json!({ "undo": run }));
    assert_eq!(undone["record"]["status"], "undone", "{undone}");
    assert_eq!(
        fs::read_to_string(root.join("notes/Cameras.md")).unwrap(),
        "# Cameras\n\nRollei.\n\nLeica, and Nikon.\n"
    );
}

#[test]
fn a_long_diff_is_shown_whole_when_asked() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let long: String = (0..1000).map(|n| format!("Line {n}.\n")).collect();
    let (run, _) = lint_writing(&mut provider, &host, &seen, &root, &format!("{PAGE}{long}"));
    for (id, full) in [("cut", false), ("whole", true)] {
        ask(
            &mut provider,
            &host,
            "wiki",
            json!({ "watch": { "id": id, "kind": "wiki-run", "run": run, "full": full } }),
        );
        let review = view(&seen, "wiki", id).unwrap();
        let page = review["pages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|page| page["path"] == "wiki/Rollei.md")
            .unwrap()
            .clone();
        let lines = page["diff"].as_array().unwrap();
        assert_eq!(page["truncated"], !full, "{id}");
        assert_eq!(lines.iter().any(|line| line["tag"] == "more"), !full);
        if full {
            assert_eq!(lines.last().unwrap()["line"], "Line 999.");
        }
    }
}

#[test]
fn a_run_whose_commit_was_made_before_the_app_quit_keeps_its_review() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let (run, record) = lint_writing(&mut provider, &host, &seen, &root, PAGE);
    let commit = record["commit"].clone();
    // As `finish` leaves it on disk just before marking the run done.
    let file = root.join(super::super::RUNS);
    let mut runs: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    runs[0]["status"] = json!("running");
    runs[0]["commit"] = Value::Null;
    fs::write(&file, serde_json::to_vec(&runs).unwrap()).unwrap();

    super::super::recover(provider.vault.as_ref().unwrap());
    let runs: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(runs[0]["id"], run.as_str());
    assert_eq!(runs[0]["status"], "review", "{runs}");
    assert_eq!(runs[0]["commit"], commit);
    assert_eq!(head_message(&provider).0, "lint: wiki");
    assert!(
        fs::read_to_string(root.join("log.md"))
            .unwrap()
            .contains(&format!("## [{DAY}] lint | wiki"))
    );
    let rejected = wiki(&mut provider, &host, &seen, json!({ "reject": run }));
    assert_eq!(rejected["record"]["status"], "rejected", "{rejected}");
    assert!(!root.join("wiki/Rollei.md").exists());
}
