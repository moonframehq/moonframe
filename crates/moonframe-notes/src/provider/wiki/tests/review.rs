//! What a run's review must keep: every run reachable, a long diff shown
//! whole before it is accepted, a failed accept retried, and a run whose
//! commit was made before the app quit.

use {
    super::{DAY, PAGE, lint_writing, persons_line, start, wiki, write},
    crate::provider::{
        QUIET,
        tests::{ask, last, view},
    },
    moonframe_providers::Native,
    serde_json::{Value, json},
    std::{fs, thread, time::Duration},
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
    // Not `Locked`, which an editor's save takes as final and drops.
    assert!(matches!(saved, Err(crate::Error::Invalid(_))), "{saved:?}");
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
    // And a commit came after the run's own: a person's edit, swept.
    write(&root, "notes/Later.md", "# Later\n");
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    super::super::recover(provider.vault.as_mut().unwrap());
    let runs: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(runs[0]["id"], run.as_str());
    assert_eq!(runs[0]["status"], "review", "{runs}");
    assert_eq!(runs[0]["commit"], commit);
    assert!(
        fs::read_to_string(root.join("log.md"))
            .unwrap()
            .contains(&format!("## [{DAY}] lint | wiki"))
    );
    let rejected = wiki(&mut provider, &host, &seen, json!({ "reject": run }));
    assert_eq!(rejected["record"]["status"], "rejected", "{rejected}");
    assert!(!root.join("wiki/Rollei.md").exists());
}

#[test]
fn an_editors_save_of_a_page_the_run_writes_waits_for_the_run_to_end() {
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
    let mine = format!("{PAGE}\nMy own line.\n");
    ask(
        &mut provider,
        &host,
        "wiki",
        json!({ "save": { "path": "wiki/Rollei.md", "text": mine, "base": PAGE }, "id": "s" }),
    );
    thread::sleep(QUIET + Duration::from_millis(50));
    provider.tick(&host);
    let held = last(&seen, "wiki", |msg| msg["action"] == "save").unwrap();
    assert_eq!(held["ok"], false, "{held}");
    assert_ne!(held["kept"], false, "{held}");
    assert_eq!(
        fs::read_to_string(root.join("wiki/Rollei.md")).unwrap(),
        PAGE
    );

    wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    // Tried again on its own as the wait after each failure ends.
    let mut saved = Value::Null;
    for _ in 0..40 {
        thread::sleep(Duration::from_millis(100));
        provider.tick(&host);
        saved = last(&seen, "wiki", |msg| msg["action"] == "save").unwrap();
        if saved["ok"] == true {
            break;
        }
    }
    assert_eq!(saved["ok"], true, "{saved}");
    assert_eq!(
        fs::read_to_string(root.join("wiki/Rollei.md")).unwrap(),
        mine
    );
}

#[test]
fn undo_takes_back_every_accept_of_a_page_newest_first() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "---\nowner: human\n---\n# Mine\n\nMy own words.\n\nMore.\n";
    write(&root, "wiki/Mine.md", mine);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "wiki" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    let drafts = begun["drafts"].as_str().unwrap().to_string();
    // Refused as it stands, so proposed first; then two drafts, in order of
    // their paths: one that will fail at first, and another to the same page.
    write(
        &root,
        "wiki/Mine.md",
        "---\nowner: human\n---\n# Mine\n\nMy own words, the agent's.\n\nMore.\n",
    );
    write(&root, &format!("{drafts}/notes/New.md"), "# New\n");
    write(
        &root,
        &format!("{drafts}/wiki/Mine.md"),
        "---\nowner: human\n---\n# Mine\n\nMy own words.\n\nMore, drafted.\n",
    );
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let reviewed = ids(&finished["record"]);
    assert_eq!(reviewed.len(), 3, "{finished}");

    write(&root, "notes/New.md", "# New, mine\n");
    let first = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": run, "reviewed": reviewed }),
    );
    assert_eq!(first["record"]["status"], "review", "{first}");
    fs::remove_file(root.join("notes/New.md")).unwrap();
    let second = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": run, "reviewed": reviewed }),
    );
    assert_eq!(second["record"]["status"], "accepted", "{second}");
    let both = fs::read_to_string(root.join("wiki/Mine.md")).unwrap();
    assert!(
        both.contains("the agent's") && both.contains("drafted"),
        "{both}"
    );

    let undone = wiki(&mut provider, &host, &seen, json!({ "undo": run }));
    assert_eq!(undone["warnings"], json!([]), "{undone}");
    assert_eq!(fs::read_to_string(root.join("wiki/Mine.md")).unwrap(), mine);
    assert!(!root.join("notes/New.md").exists());
}

#[test]
fn undo_of_a_page_the_run_wrote_and_proposed_leaves_it_the_assistants() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let (first, _) = lint_writing(&mut provider, &host, &seen, &root, PAGE);
    wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": first, "reviewed": [] }),
    );

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "again" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    let drafts = begun["drafts"].as_str().unwrap().to_string();
    write(
        &root,
        "wiki/Rollei.md",
        &PAGE.replace("since 1929", "since 1920"),
    );
    write(
        &root,
        &format!("{drafts}/wiki/Rollei.md"),
        &format!("{PAGE}\nA drafted line.\n"),
    );
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let reviewed = ids(&finished["record"]);
    let accepted = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": run, "reviewed": reviewed }),
    );
    assert_eq!(accepted["record"]["status"], "accepted", "{accepted}");

    let undone = wiki(&mut provider, &host, &seen, json!({ "undo": run }));
    assert_eq!(undone["warnings"], json!([]), "{undone}");
    assert_eq!(
        fs::read_to_string(root.join("wiki/Rollei.md")).unwrap(),
        PAGE
    );
    let claim = "Twin-lens reflex cameras since 1929 ([[raw/Rollei history]]).";
    assert!(!persons_line(&provider, &root, "wiki/Rollei.md", claim));
}

#[test]
fn a_save_waiting_on_a_run_as_the_app_quits_is_written_as_it_opens_again() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    write(&root, "wiki/Rollei.md", PAGE);
    wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "wiki" } }),
    );
    write(&root, "wiki/Other.md", PAGE);
    let mine = format!("{PAGE}\nMy own line.\n");
    ask(
        &mut provider,
        &host,
        "wiki",
        json!({ "save": { "path": "wiki/Rollei.md", "text": mine, "base": PAGE }, "id": "s" }),
    );
    thread::sleep(QUIET + Duration::from_millis(50));
    provider.tick(&host);
    let held = last(&seen, "wiki", |msg| msg["action"] == "save").unwrap();
    assert_eq!(held["ok"], false, "{held}");

    // Quitting ends nothing: the agent may still be writing.
    drop(provider);
    assert_eq!(
        fs::read_to_string(root.join("wiki/Rollei.md")).unwrap(),
        PAGE
    );

    let (provider, _host, _seen) = start(&root);
    assert_eq!(
        fs::read_to_string(root.join("wiki/Rollei.md")).unwrap(),
        mine
    );
    let history = provider.vault.as_ref().unwrap().history().unwrap();
    let log = history.log_all(2, None).unwrap();
    assert_eq!(log[0].actor, Some(crate::Actor::You), "{log:?}");
    assert_eq!(log[1].message.trim(), "lint: wiki (cut short)");
    assert_eq!(log[1].actor, Some(crate::Actor::Assistant));
    assert!(
        !root
            .join(".commonplace/wiki/held")
            .read_dir()
            .unwrap()
            .any(|_| true)
    );
}

#[test]
fn an_agents_save_kept_at_quit_is_checked_as_an_agents() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "# Mine\n\nMy own words.\n";
    // Written elsewhere before the run, so swept as the person's.
    write(&root, "wiki/Mine.md", mine);
    wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "wiki" } }),
    );
    // A writer that is not one of the person's editors.
    ask(
        &mut provider,
        &host,
        "agent",
        json!({ "save": { "path": "wiki/Mine.md", "text": "# Mine\n\nRewritten.\n", "base": mine }, "id": "s" }),
    );
    thread::sleep(QUIET + Duration::from_millis(50));
    provider.tick(&host);
    drop(provider);

    let (provider, _host, _seen) = start(&root);
    assert_eq!(fs::read_to_string(root.join("wiki/Mine.md")).unwrap(), mine);
    let history = provider.vault.as_ref().unwrap().history().unwrap();
    assert_ne!(
        history.log_all(1, None).unwrap()[0].actor,
        Some(crate::Actor::You)
    );
    assert!(
        !root
            .join(".commonplace/wiki/held")
            .read_dir()
            .unwrap()
            .any(|_| true)
    );
}

#[test]
fn only_saves_of_pages_a_run_holds_are_replayed() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (provider, _host, _seen) = start(&root);
    let welcome = fs::read_to_string(root.join("notes/Welcome.md")).unwrap();
    drop(provider);
    let held = root.join(".commonplace/wiki/held");
    fs::create_dir_all(&held).unwrap();
    fs::write(
        held.join("01AAAAAAAAAAAAAAAAAAAAAAAA.json"),
        json!({ "path": "notes/Welcome.md", "text": "# Gone\n", "base": null, "automated": false })
            .to_string(),
    )
    .unwrap();
    let (_provider, _host, _seen) = start(&root);
    assert_eq!(
        fs::read_to_string(root.join("notes/Welcome.md")).unwrap(),
        welcome
    );
    assert!(!held.read_dir().unwrap().any(|_| true));
}

#[cfg(unix)]
#[test]
fn a_held_save_that_cannot_be_read_is_kept_for_later() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (provider, _host, _seen) = start(&root);
    drop(provider);
    let held = root.join(".commonplace/wiki/held");
    fs::create_dir_all(&held).unwrap();
    let file = held.join("01AAAAAAAAAAAAAAAAAAAAAAAA.json");
    fs::write(&file, "{}").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&file).is_ok() {
        // Running as root: nothing is unreadable.
        return;
    }
    let (_provider, _host, _seen) = start(&root);
    assert!(file.exists());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
}

#[cfg(unix)]
#[test]
fn a_held_folder_leading_elsewhere_is_left_alone() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (provider, _host, _seen) = start(&root);
    drop(provider);
    let elsewhere = temp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let theirs = elsewhere.join("01AAAAAAAAAAAAAAAAAAAAAAAA.json");
    fs::write(&theirs, "not a save").unwrap();
    fs::create_dir_all(root.join(".commonplace/wiki")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, root.join(".commonplace/wiki/held")).unwrap();
    let (_provider, _host, _seen) = start(&root);
    assert!(theirs.exists());
}
