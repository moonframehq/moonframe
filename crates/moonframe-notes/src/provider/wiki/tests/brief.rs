//! A briefing run (plans/commonplace.md 7.3): the agent writes an HTML
//! briefing and its companion note, the run is one commit and one log
//! entry reviewed whole, the briefing's words are found by search, and the
//! note view sends its HTML for `ui.html`.

use {
    super::{DAY, start, wiki, write},
    crate::provider::tests::{ask, view},
    moonframe_providers::Native,
    serde_json::{Value, json},
    std::{fs, thread, time::Duration},
};

const HTML: &str = "<!doctype html><html><head><style>body{font:14px sans-serif}</style></head><body><h1>Sleep and memory</h1><p>Consolidation happens overnight, see [[Welcome]] and <a href=\"note:Welcome\">this note</a>.</p></body></html>";

const COMPANION: &str = "---\ntype: briefing\nsources:\n  - \"[[Welcome]]\"\nprompt: Brief me on sleep and memory\n---\nHow sleep consolidates memory.\n";

fn paths(record: &Value) -> Vec<&str> {
    record["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["path"].as_str().unwrap())
        .collect()
}

#[test]
fn a_briefing_is_one_run_found_by_search_and_shown_as_html() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "brief", "title": "Sleep and memory" } }),
    );
    assert_eq!(begun["ok"], true, "{begun}");
    let run = begun["run"].as_str().unwrap().to_string();
    let base = begun["briefing"].as_str().unwrap().to_string();
    assert_eq!(base, format!("briefings/{DAY}-sleep-and-memory"));

    write(&root, &format!("{base}.html"), HTML);
    write(&root, &format!("{base}.md"), COMPANION);
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let record = &finished["record"];
    assert_eq!(record["status"], "review", "{finished}");
    assert_eq!(record["warnings"], json!([]), "{finished}");
    let html = format!("{base}.html");
    let companion = format!("{base}.md");
    assert_eq!(paths(record), [html.as_str(), companion.as_str(), "log.md"]);
    let log = fs::read_to_string(root.join("log.md")).unwrap();
    assert!(
        log.contains(&format!(
            "## [{DAY}] brief | Sleep and memory\n\n- Created `{html}`, `{companion}`\n"
        )),
        "{log}"
    );
    let history = provider.vault.as_ref().unwrap().history().unwrap();
    let head = history.log_all(1, None).unwrap().remove(0);
    assert_eq!(head.message.trim(), "brief: Sleep and memory");
    assert!(history.dirty_paths().unwrap().is_empty());

    // The briefing's own words find its companion.
    ask(
        &mut provider,
        &host,
        "wiki",
        json!({ "watch": { "id": "found", "kind": "search", "q": "consolidation overnight" } }),
    );
    ask(
        &mut provider,
        &host,
        "wiki",
        json!({ "watch": { "id": "note", "kind": "note", "path": companion } }),
    );
    for _ in 0..50 {
        provider.tick(&host);
        if view(&seen, "wiki", "found").is_some() && view(&seen, "wiki", "note").is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let found = view(&seen, "wiki", "found").unwrap();
    assert_eq!(found["rows"][0]["path"], companion.as_str(), "{found}");
    let note = view(&seen, "wiki", "note").unwrap();
    let shown = note["briefing"]["html"].as_str().unwrap();
    assert!(
        shown.contains("see <a href=\"note:Welcome\">Welcome</a> and"),
        "{shown}"
    );
    assert!(shown.contains("<style>body{font:14px sans-serif}</style>"));

    // An edit of the HTML alone indexes the companion again.
    fs::write(root.join(&html), HTML.replace("Consolidation", "Replay")).unwrap();
    provider.vault.as_ref().unwrap().absorb_external().unwrap();
    let index = provider.vault.as_ref().unwrap().reader().unwrap();
    let hits = index.search("replay", 0, 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, companion);
    assert!(index.search("consolidation", 0, 10).unwrap().is_empty());
}

#[test]
fn rejecting_a_briefing_takes_both_files_back() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "brief", "title": "Cameras" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    let base = begun["briefing"].as_str().unwrap().to_string();
    // The HTML alone: the run says its companion is missing.
    write(&root, &format!("{base}.html"), HTML);
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let warnings = finished["record"]["warnings"].to_string();
    assert!(warnings.contains("has no companion note"), "{warnings}");

    let rejected = wiki(&mut provider, &host, &seen, json!({ "reject": run }));
    assert_eq!(rejected["record"]["status"], "rejected", "{rejected}");
    assert!(!root.join(format!("{base}.html")).exists());
    let log = fs::read_to_string(root.join("log.md")).unwrap_or_default();
    assert!(!log.contains("brief | Cameras"), "{log}");
}

#[test]
fn a_lint_run_is_given_a_place_for_its_report() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "lint", "title": "wiki" } }),
    );
    assert_eq!(
        begun["briefing"],
        format!("briefings/{DAY}-wiki-health").as_str()
    );
}

#[test]
fn a_briefing_whose_companion_is_the_persons_is_theirs_too() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "---\ntype: briefing\nowner: human\n---\nMine.\n";
    write(&root, "briefings/a.md", mine);
    write(&root, "briefings/a.html", HTML);
    write(&root, "briefings/b.md", mine);
    write(&root, "briefings/c.md", mine);
    write(&root, "briefings/caf\u{e9}.md", mine);
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    // A run rewrites the HTML of a person's briefing, and adds one beside
    // another of theirs.
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "brief", "title": "Again" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    write(&root, "briefings/a.html", "<p>overwritten</p>");
    write(&root, "briefings/b.html", "<p>new</p>");
    // Named in another case, as a case-insensitive disk pairs it.
    write(&root, "briefings/C.html", "<p>new</p>");
    // And in another Unicode form (NFD beside an NFC companion).
    write(&root, "briefings/cafe\u{301}.html", "<p>new</p>");
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let warnings = finished["record"]["warnings"].to_string();
    assert!(
        warnings.contains("briefings/a.html: kept as a proposal"),
        "{warnings}"
    );
    assert!(
        warnings.contains("briefings/b.html: kept as a proposal"),
        "{warnings}"
    );
    assert_eq!(
        fs::read_to_string(root.join("briefings/a.html")).unwrap(),
        HTML
    );
    assert!(!root.join("briefings/b.html").exists());
    let waiting = crate::proposals::proposal_files(&root, Some(&run)).unwrap();
    assert!(
        warnings.contains("briefings/C.html: kept as a proposal"),
        "{warnings}"
    );
    assert!(
        warnings.contains("cafe\u{301}.html: kept as a proposal"),
        "{warnings}"
    );
    assert_eq!(waiting.len(), 4);
}

#[test]
fn a_persons_briefing_rewritten_under_another_case_is_put_back() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "---\ntype: briefing\nowner: human\n---\nMine.\n";
    write(&root, "briefings/a.md", mine);
    write(&root, "briefings/a.html", HTML);
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "brief", "title": "Case" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    // The agent deletes it and writes it again in another case: on a
    // case-insensitive disk one file, on a case-sensitive one two.
    fs::remove_file(root.join("briefings/a.html")).unwrap();
    write(&root, "briefings/A.html", "<p>overwritten</p>");
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let warnings = finished["record"]["warnings"].to_string();
    assert!(warnings.contains("kept as a proposal"), "{warnings}");
    // The person's text is back, and nothing the agent wrote is left on disk.
    assert_eq!(
        fs::read_to_string(root.join("briefings/a.html")).unwrap(),
        HTML
    );
    let names: Vec<String> = fs::read_dir(root.join("briefings"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        !names.iter().any(|name| name == "A.html") || names.iter().all(|name| name != "a.html"),
        "{names:?}"
    );
    for name in &names {
        if name.ends_with(".html") {
            assert_eq!(
                fs::read_to_string(root.join("briefings").join(name)).unwrap(),
                HTML
            );
        }
    }
    let history = provider.vault.as_ref().unwrap().history().unwrap();
    assert!(
        history.dirty_paths().unwrap().is_empty(),
        "{:?}",
        history.dirty_paths()
    );
}

#[test]
fn a_briefing_kept_aside_is_written_as_it_was_when_accepted() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    write(
        &root,
        "briefings/b.md",
        "---\ntype: briefing\nowner: human\n---\nMine.\n",
    );
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "brief", "title": "Aside" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    let html = "<p>Spindles and recall.</p>";
    write(&root, "briefings/b.html", html);
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let reviewed: Vec<Value> = finished["record"]["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].clone())
        .collect();
    assert_eq!(reviewed.len(), 1, "{finished}");

    let accepted = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "accept": run, "reviewed": reviewed }),
    );
    assert_eq!(accepted["record"]["status"], "accepted", "{accepted}");
    // No note frontmatter put before the report, and its words are found.
    assert_eq!(
        fs::read_to_string(root.join("briefings/b.html")).unwrap(),
        html
    );
    let index = provider.vault.as_ref().unwrap().reader().unwrap();
    let hits = index.search("spindles", 0, 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].path, "briefings/b.md");
}

#[test]
fn a_briefing_spelt_html_in_capitals_beside_a_persons_companion_is_theirs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    write(
        &root,
        "briefings/b.md",
        "---\ntype: briefing\nowner: human\n---\nMine.\n",
    );
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "brief", "title": "Capitals" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    // A case-insensitive disk opens this for `b.html`, beside `b.md`.
    write(&root, "briefings/b.HTML", "<p>slipped in</p>");
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let warnings = finished["record"]["warnings"].to_string();
    assert!(
        warnings.contains("briefings/b.HTML: kept as a proposal"),
        "{warnings}"
    );
    assert!(!root.join("briefings/b.HTML").exists());
    assert!(!root.join("briefings/b.html").exists());
}

#[test]
fn a_page_rewritten_under_another_case_is_judged_as_that_page() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "# Page\n\nWhat I wrote.\n";
    write(&root, "wiki/page.md", mine);
    if !root.join("wiki/PAGE.md").exists() {
        // A case-sensitive disk keeps two spellings apart: nothing to alias.
        return;
    }
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "ingest", "title": "Case" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    fs::remove_file(root.join("wiki/page.md")).unwrap();
    write(&root, "wiki/Page.md", "# Page\n\nThe agent's instead.\n");
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let warnings = finished["record"]["warnings"].to_string();
    assert!(
        warnings.contains("wiki/page.md: kept as a proposal"),
        "{warnings}"
    );
    let names: Vec<String> = fs::read_dir(root.join("wiki"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["page.md".to_string()]);
    assert_eq!(fs::read_to_string(root.join("wiki/page.md")).unwrap(), mine);

    // Rejecting the run never takes the page for one it added.
    wiki(&mut provider, &host, &seen, json!({ "reject": run }));
    assert_eq!(fs::read_to_string(root.join("wiki/page.md")).unwrap(), mine);
}

#[test]
fn a_folder_rewritten_under_another_case_gets_its_name_back() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "# Page\n\nWhat I wrote.\n";
    write(&root, "wiki/sub/page.md", mine);
    if !root.join("wiki/SUB/PAGE.md").exists() {
        return;
    }
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "ingest", "title": "Folder" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    fs::remove_dir_all(root.join("wiki/sub")).unwrap();
    write(
        &root,
        "wiki/Sub/Page.md",
        "# Page\n\nThe agent's instead.\n",
    );
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let warnings = finished["record"]["warnings"].to_string();
    assert!(
        warnings.contains("wiki/sub/page.md: kept as a proposal"),
        "{warnings}"
    );
    let names = |dir: &str| -> Vec<String> {
        fs::read_dir(root.join(dir))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    };
    assert_eq!(names("wiki"), vec!["sub".to_string()]);
    assert_eq!(names("wiki/sub"), vec!["page.md".to_string()]);
    assert_eq!(
        fs::read_to_string(root.join("wiki/sub/page.md")).unwrap(),
        mine
    );
}
