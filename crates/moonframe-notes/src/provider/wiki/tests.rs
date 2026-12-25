//! The wiki loop driven as the wiki mod drives it, with the agent's writes
//! made by hand: a run begins, writes, ends, and is reviewed.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::super::{
        Provider,
        tests::{Seen, ask, host_with, last, view, wait_ready},
    },
    moonframe_providers::{Handle, Native},
    serde_json::{Value, json},
    std::{fs, path::Path},
};

// keep-sorted start
mod brief;
mod review;
mod spelling;
mod two_apps;
mod two_apps_bench;
// keep-sorted end

const DAY: &str = "2026-12-21";

fn start(root: &Path) -> (Provider, Handle, Seen) {
    let (host, seen) = host_with(
        root,
        json!({ "writers": ["wiki", "agent"], "editors": ["wiki"] }),
    );
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    provider.clock = Some(DAY.to_string());
    wait_ready(&mut provider, &host, &seen);
    (provider, host, seen)
}

/// Sends `wiki` and returns its answer.
fn wiki(provider: &mut Provider, host: &Handle, seen: &Seen, wiki: Value) -> Value {
    ask(provider, host, "wiki", json!({ "wiki": wiki, "id": "w" }));
    last(seen, "wiki", |msg| {
        msg["reply"] == "w" && msg["action"] == "wiki"
    })
    .unwrap()
}

fn head_message(provider: &Provider) -> (String, Option<crate::Actor>) {
    let history = provider.vault.as_ref().unwrap().history().unwrap();
    let entry = history.log_all(1, None).unwrap().remove(0);
    (entry.message.trim().to_string(), entry.actor)
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

const PAGE: &str = "---\nchecked: 2026-12-21\n---\n# Rollei\n\nTwin-lens reflex cameras since 1929 ([[raw/Rollei history]]).\n";

#[test]
fn an_ingest_is_one_commit_and_one_log_entry_reviewed_whole() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    write(
        &root,
        "raw/Rollei history.md",
        "# Rollei history\n\nFounded 1920.\n",
    );
    let welcome = fs::read_to_string(root.join("notes/Welcome.md")).unwrap();

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "ingest", "title": "Rollei history" } }),
    );
    assert_eq!(begun["ok"], true, "{begun}");
    let run = begun["run"].as_str().unwrap().to_string();
    let drafts = begun["drafts"].as_str().unwrap().to_string();
    // The source made before the run was taken in as made elsewhere.
    assert_eq!(head_message(&provider).0, "Edited outside Moonbase");

    // The agent writes its pages, and proposes a change to a person's note.
    write(&root, "wiki/Rollei.md", PAGE);
    // Added to, not rewritten: the starter's lines count as the person's.
    let index = fs::read_to_string(root.join("index.md")).unwrap();
    write(
        &root,
        "index.md",
        &format!("{index}\n## Companies\n\n- [[Rollei]]: camera maker\n"),
    );
    write(
        &root,
        &format!("{drafts}/notes/Welcome.md"),
        &format!("{welcome}\nSee [[Rollei]].\n"),
    );
    // The sweep runs meanwhile and leaves the run's pages alone.
    provider.vault.as_ref().unwrap().absorb_external().unwrap();
    assert_eq!(head_message(&provider).0, "Edited outside Moonbase");

    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let record = &finished["record"];
    assert_eq!(record["status"], "review", "{finished}");
    assert_eq!(
        head_message(&provider),
        (
            "ingest: Rollei history".to_string(),
            Some(crate::Actor::Assistant)
        )
    );
    let paths: Vec<&str> = record["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, ["index.md", "wiki/Rollei.md", "log.md"]);
    assert_eq!(record["proposals"][0]["path"], "notes/Welcome.md");
    assert_eq!(record["warnings"], json!([]));
    let log = fs::read_to_string(root.join("log.md")).unwrap();
    assert!(log.contains("## [2026-12-21] ingest | Rollei history\n\n- Created `wiki/Rollei.md`\n- Updated `index.md`\n- Proposed changes to `notes/Welcome.md`\n"), "{log}");
    // The draft is now the vault's own proposal, grouped by the run.
    assert!(!root.join(&drafts).exists());
    let waiting = crate::proposals::proposal_files(&root, Some(&run)).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].1.path, "notes/Welcome.md");
    assert_eq!(waiting[0].1.base.as_deref(), Some(welcome.as_str()));
    assert_eq!(
        waiting[0].1.reason,
        "Drafted by the run ingest: Rollei history"
    );
    // The person's note is untouched until they accept.
    assert_eq!(
        fs::read_to_string(root.join("notes/Welcome.md")).unwrap(),
        welcome
    );

    // The review screen: each page's diff.
    ask(
        &mut provider,
        &host,
        "wiki",
        json!({ "watch": { "id": "review", "kind": "wiki-run", "run": run } }),
    );
    let review = view(&seen, "wiki", "review").unwrap();
    assert_eq!(review["pages"][1]["diff"][0]["tag"], "insert");
    assert_eq!(
        review["proposals"][0]["diff"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()["line"],
        "See [[Rollei]]."
    );

    // One the run gains after the review was shown is not accepted unseen.
    let late = crate::proposals::propose_at(
        &root,
        "notes/Late.md",
        "# Late\n",
        None,
        "after the review",
        "assistant",
        Some(&run),
    )
    .unwrap();
    let reviewed: Vec<&Value> = review["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["id"])
        .collect();
    let accepted = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": run, "reviewed": reviewed }),
    );
    assert_eq!(accepted["record"]["status"], "accepted", "{accepted}");
    assert!(
        fs::read_to_string(root.join("notes/Welcome.md"))
            .unwrap()
            .ends_with("See [[Rollei]].\n")
    );
    assert_eq!(
        head_message(&provider),
        (
            "Accept ingest: Rollei history".to_string(),
            Some(crate::Actor::You)
        )
    );
    let waiting = crate::proposals::proposal_files(&root, Some(&run)).unwrap();
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].1.id, late.id);
    assert!(!root.join("notes/Late.md").exists());

    // Undo takes the whole run back, the accepted proposal too.
    let undone = wiki(&mut provider, &host, &seen, json!({ "undo": run }));
    assert_eq!(undone["record"]["status"], "undone", "{undone}");
    assert_eq!(undone["warnings"], json!([]));
    assert!(!root.join("wiki/Rollei.md").exists());
    assert_eq!(fs::read_to_string(root.join("index.md")).unwrap(), index);
    assert_eq!(
        fs::read_to_string(root.join("notes/Welcome.md")).unwrap(),
        welcome
    );
    assert!(
        !fs::read_to_string(root.join("log.md"))
            .unwrap()
            .contains("Rollei")
    );

    ask(
        &mut provider,
        &host,
        "wiki",
        json!({ "watch": { "id": "runs", "kind": "wiki-runs" } }),
    );
    let runs = view(&seen, "wiki", "runs").unwrap();
    assert_eq!(runs["rows"][0]["status"], "undone");
}

#[test]
fn a_page_a_person_owns_comes_back_as_a_proposal_and_reject_takes_the_run_back() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "---\nowner: human\n---\n# Mine\n\nMy own words.\n";
    write(&root, "wiki/Mine.md", mine);

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "vault" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    write(
        &root,
        "wiki/Mine.md",
        "---\nowner: human\n---\n# Mine\n\nThe agent's words.\n",
    );
    write(&root, "wiki/Loose.md", "# Loose\n\nNo source here.\n");
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let record = &finished["record"];
    assert_eq!(fs::read_to_string(root.join("wiki/Mine.md")).unwrap(), mine);
    assert_eq!(record["proposals"][0]["path"], "wiki/Mine.md");
    let warnings = record["warnings"].to_string();
    assert!(warnings.contains("owner: human"), "{warnings}");
    assert!(
        warnings.contains("wiki/Loose.md has no `checked:` date"),
        "{warnings}"
    );
    assert!(
        warnings.contains("wiki/Loose.md links no raw/ source"),
        "{warnings}"
    );

    let rejected = wiki(&mut provider, &host, &seen, json!({ "reject": run }));
    assert_eq!(rejected["record"]["status"], "rejected", "{rejected}");
    assert!(!root.join("wiki/Loose.md").exists());
    assert_eq!(fs::read_to_string(root.join("wiki/Mine.md")).unwrap(), mine);
    assert_eq!(head_message(&provider).0, "Reject lint: vault");
    assert!(
        crate::proposals::proposal_files(&root, Some(&run))
            .unwrap()
            .is_empty()
    );
    // Decided: it cannot be accepted after.
    let again = wiki(&mut provider, &host, &seen, json!({ "accept": run }));
    assert_eq!(again["ok"], false);
}

#[test]
fn a_question_leaves_no_trace_until_filed_back() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "query", "title": "What is a TLR?" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    // One run at a time.
    let second = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "vault" } }),
    );
    assert_eq!(second["ok"], false);
    let before = head_message(&provider);
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    assert_eq!(finished["dropped"], true, "{finished}");
    assert_eq!(head_message(&provider), before);
    assert!(
        !root.join("log.md").exists()
            || !fs::read_to_string(root.join("log.md"))
                .unwrap()
                .contains("TLR")
    );

    let filed = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "file_back": { "question": "What is a TLR?", "answer": "A camera with two lenses ([[raw/Rollei history]])." } }),
    );
    assert_eq!(filed["path"], "wiki/What is a TLR.md", "{filed}");
    let page = fs::read_to_string(root.join("wiki/What is a TLR.md")).unwrap();
    assert!(page.contains("checked: 2026-12-21") && page.contains("type: answer"));
    assert!(
        fs::read_to_string(root.join("index.md"))
            .unwrap()
            .contains("- [[What is a TLR]]: A camera with two lenses")
    );
    assert!(
        fs::read_to_string(root.join("log.md"))
            .unwrap()
            .contains("## [2026-12-21] query | What is a TLR?")
    );
    assert_eq!(
        head_message(&provider),
        (
            "query: What is a TLR?".to_string(),
            Some(crate::Actor::Assistant)
        )
    );
}

#[test]
fn lint_finds_unsourced_and_stale_pages_itself() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    write(&root, "wiki/Fresh.md", PAGE);
    write(
        &root,
        "wiki/Old.md",
        "---\nchecked: 2025-01-01\n---\n# Old\n\nSee [[raw/x]].\n",
    );
    write(
        &root,
        "wiki/Bare.md",
        "# Bare\n\nNothing cited. [[Fresh]] [[Old]] [[Bare]]\n",
    );
    write(&root, "raw/x.md", "x\n");
    write(&root, "raw/Rollei history.md", "x\n");
    write(&root, ".commonplace/.keep", "");
    let (mut provider, host, seen) = start(&root);
    ask(
        &mut provider,
        &host,
        "wiki",
        json!({ "watch": { "id": "lint", "kind": "lint" } }),
    );
    let lint = view(&seen, "wiki", "lint").unwrap();
    let paths = |key: &str| -> Vec<String> {
        lint[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["path"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(paths("unsourced"), ["wiki/Bare.md"], "{lint}");
    assert_eq!(paths("stale"), ["wiki/Bare.md", "wiki/Old.md"], "{lint}");
    assert_eq!(lint["stale_days"], 90);
}

#[test]
fn only_a_persons_editor_runs_the_wiki() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    ask(
        &mut provider,
        &host,
        "agent",
        json!({ "wiki": { "begin": { "op": "lint", "title": "vault" } }, "id": "a" }),
    );
    let answer = last(&seen, "agent", |msg| msg["reply"] == "a").unwrap();
    assert_eq!(answer["ok"], false);
    // A run's diffs hold text a person may since have removed.
    ask(
        &mut provider,
        &host,
        "agent",
        json!({ "watch": { "id": "run", "kind": "wiki-run", "run": "w1" } }),
    );
    let data = view(&seen, "agent", "run").unwrap();
    assert!(
        data["error"].as_str().unwrap().contains("editors"),
        "{data}"
    );
}

#[test]
fn a_run_cut_short_is_checked_as_a_finished_one_and_kept_for_review() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "---\nowner: human\n---\n# Mine\n\nMy own words.\n";
    write(&root, "wiki/Mine.md", mine);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "vault" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    let drafts = begun["drafts"].as_str().unwrap().to_string();
    write(
        &root,
        "wiki/Mine.md",
        "---\nowner: human\n---\n# Mine\n\nThe agent's words.\n",
    );
    write(&root, "wiki/New.md", PAGE);
    write(
        &root,
        &format!("{drafts}/notes/Welcome.md"),
        "# Welcome\n\nRewritten.\n",
    );

    // The app quits mid-run; the vault opens again.
    super::recover(provider.vault.as_mut().unwrap());
    assert_eq!(fs::read_to_string(root.join("wiki/Mine.md")).unwrap(), mine);
    assert_eq!(
        head_message(&provider),
        (
            "lint: vault (cut short)".to_string(),
            Some(crate::Actor::Assistant)
        )
    );
    assert!(!root.join(&drafts).exists());
    let waiting = crate::proposals::proposal_files(&root, Some(&run)).unwrap();
    let paths: Vec<&str> = waiting.iter().map(|(_, p)| p.path.as_str()).collect();
    assert_eq!(paths, ["wiki/Mine.md"]);
    ask(
        &mut provider,
        &host,
        "wiki",
        json!({ "watch": { "id": "runs", "kind": "wiki-runs" } }),
    );
    let runs = view(&seen, "wiki", "runs").unwrap();
    assert_eq!(runs["rows"][0]["status"], "review", "{runs}");
    assert!(!provider.vault.as_ref().unwrap().wiki_held());
}

/// One lint run that writes `text` as `wiki/Rollei.md`: its id and record.
fn lint_writing(
    provider: &mut Provider,
    host: &Handle,
    seen: &Seen,
    root: &Path,
    text: &str,
) -> (String, Value) {
    let begun = wiki(
        provider,
        host,
        seen,
        json!({ "begin": { "op": "lint", "title": "wiki" } }),
    );
    let id = begun["run"].as_str().unwrap().to_string();
    write(root, "wiki/Rollei.md", text);
    let finished = wiki(provider, host, seen, json!({ "finish": id }));
    (id, finished["record"].clone())
}

#[test]
fn a_rejected_run_leaves_the_assistants_text_the_assistants() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    lint_writing(&mut provider, &host, &seen, &root, PAGE);
    let (second, record) = lint_writing(
        &mut provider,
        &host,
        &seen,
        &root,
        &PAGE.replace("since 1929", "from 1929"),
    );
    assert_eq!(record["warnings"], json!([]), "{record}");
    let rejected = wiki(&mut provider, &host, &seen, json!({ "reject": second }));
    assert_eq!(rejected["record"]["status"], "rejected", "{rejected}");
    assert_eq!(
        fs::read_to_string(root.join("wiki/Rollei.md")).unwrap(),
        PAGE
    );
    // The text put back is still the assistant's: a later run may change it.
    let (_, record) = lint_writing(
        &mut provider,
        &host,
        &seen,
        &root,
        &PAGE.replace("since 1929", "starting in 1929"),
    );
    assert_eq!(record["warnings"], json!([]), "{record}");
    assert!(
        fs::read_to_string(root.join("wiki/Rollei.md"))
            .unwrap()
            .contains("starting in 1929")
    );
}

/// Whether the agent is refused taking `line` out of `path`: it is a
/// person's.
fn persons_line(provider: &Provider, root: &Path, path: &str, line: &str) -> bool {
    let history = provider.vault.as_ref().unwrap().history().unwrap();
    let text = fs::read_to_string(root.join(path)).unwrap();
    let without = text.replace(&format!("{line}\n"), "");
    history
        .locks(path)
        .unwrap()
        .check_edit(path, &text, &without)
        .is_err()
}

#[test]
fn a_persons_edit_to_the_log_stays_theirs_through_a_run_and_its_undo() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "wiki" } }),
    );
    let id = begun["run"].as_str().unwrap().to_string();
    write(&root, "wiki/Rollei.md", PAGE);
    // The person writes in the log while the run goes.
    let log = fs::read_to_string(root.join("log.md")).unwrap();
    write(
        &root,
        "log.md",
        &format!("{log}\nMy note during the run.\n"),
    );
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": id }));
    assert_eq!(finished["record"]["status"], "review", "{finished}");
    assert!(persons_line(
        &provider,
        &root,
        "log.md",
        "My note during the run."
    ));

    let accepted = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": id, "reviewed": [] }),
    );
    assert_eq!(accepted["record"]["status"], "accepted", "{accepted}");
    // And again just before an undo, which the sweep has not seen yet.
    let log = fs::read_to_string(root.join("log.md")).unwrap();
    write(
        &root,
        "log.md",
        &format!("{log}\nMy note before the undo.\n"),
    );
    let undone = wiki(&mut provider, &host, &seen, json!({ "undo": id }));
    assert_eq!(undone["record"]["status"], "undone", "{undone}");
    assert!(persons_line(
        &provider,
        &root,
        "log.md",
        "My note before the undo."
    ));
    assert!(persons_line(
        &provider,
        &root,
        "log.md",
        "My note during the run."
    ));
}
