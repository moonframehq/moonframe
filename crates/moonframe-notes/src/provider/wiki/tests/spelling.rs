//! A run's writes under names the disk may take for other ones: a hard
//! link is a page of its own, and an HTML misnamed `.HTML` is never kept
//! as the agent's.

use {
    super::{start, wiki, write},
    serde_json::json,
};
#[cfg(unix)]
use {serde_json::Value, std::fs};

#[cfg(unix)]
fn paths(record: &Value) -> Vec<String> {
    record["pages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["path"].as_str().unwrap().to_string())
        .collect()
}

#[cfg(unix)]
#[test]
fn a_hard_link_to_a_page_is_a_page_of_its_own() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "# Page\n\nWhat I wrote.\n";
    write(&root, "wiki/page.md", mine);
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "ingest", "title": "Link" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    fs::hard_link(root.join("wiki/page.md"), root.join("wiki/copy.md")).unwrap();
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    // Judged as what it is, a page the run added, not as `page.md`.
    let pages = paths(&finished["record"]);
    assert!(pages.contains(&"wiki/copy.md".to_string()), "{finished}");
    assert!(!pages.contains(&"wiki/page.md".to_string()), "{finished}");
    assert_eq!(fs::read_to_string(root.join("wiki/page.md")).unwrap(), mine);
}

#[test]
fn an_html_misnamed_is_kept_aside_even_beside_the_agents_companion() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "brief", "title": "Misnamed" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    write(&root, "briefings/m.md", "---\ntype: briefing\n---\nMine.\n");
    write(&root, "briefings/m.HTML", "<p>report</p>");
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let warnings = finished["record"]["warnings"].to_string();
    assert!(
        warnings
            .contains("briefings/m.HTML: kept as a proposal, a briefing's HTML is named `.html`"),
        "{warnings}"
    );
    assert!(!root.join("briefings/m.HTML").exists());
}

#[cfg(unix)]
#[test]
fn a_page_respelt_and_hard_linked_is_still_that_page() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    let mine = "# Page\n\nWhat I wrote.\n";
    write(&root, "wiki/page.md", mine);
    if !root.join("wiki/PAGE.md").exists() {
        return;
    }
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "ingest", "title": "Linked" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    fs::remove_file(root.join("wiki/page.md")).unwrap();
    write(&root, "wiki/Page.md", "# Page\n\nThe agent's instead.\n");
    // A second name for it, so it has more than one.
    fs::hard_link(root.join("wiki/Page.md"), root.join("wiki/other.md")).unwrap();
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let warnings = finished["record"]["warnings"].to_string();
    assert!(
        warnings.contains("wiki/page.md: kept as a proposal"),
        "{warnings}"
    );
    assert_eq!(fs::read_to_string(root.join("wiki/page.md")).unwrap(), mine);
    wiki(&mut provider, &host, &seen, json!({ "reject": run }));
    assert_eq!(fs::read_to_string(root.join("wiki/page.md")).unwrap(), mine);
}

#[cfg(unix)]
#[test]
fn a_hard_link_spelt_in_another_case_is_a_page_of_its_own() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = start(&root);
    write(&root, "wiki/page.md", "# Page\n\nWhat I wrote.\n");
    if root.join("wiki/PAGE.md").exists() {
        // A case-insensitive disk holds one of the two names only.
        return;
    }
    provider.vault.as_ref().unwrap().absorb_external().unwrap();

    let begun = wiki(
        &mut provider,
        &host,
        &seen,
        json!({ "begin": { "op": "ingest", "title": "Case link" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    fs::hard_link(root.join("wiki/page.md"), root.join("wiki/Page.md")).unwrap();
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    // Two entries, so two pages: the new one is the run's, judged as such.
    let pages = paths(&finished["record"]);
    assert!(pages.contains(&"wiki/Page.md".to_string()), "{finished}");
}

#[cfg(unix)]
#[test]
fn a_folder_respelt_with_its_page_hard_linked_is_still_that_page() {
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
        json!({ "begin": { "op": "ingest", "title": "Folder link" } }),
    );
    let run = begun["run"].as_str().unwrap().to_string();
    fs::remove_dir_all(root.join("wiki/sub")).unwrap();
    write(
        &root,
        "wiki/Sub/page.md",
        "# Page\n\nThe agent's instead.\n",
    );
    fs::hard_link(
        root.join("wiki/Sub/page.md"),
        root.join("wiki/Sub/other.md"),
    )
    .unwrap();
    let finished = wiki(&mut provider, &host, &seen, json!({ "finish": run }));
    let warnings = finished["record"]["warnings"].to_string();
    assert!(
        warnings.contains("wiki/sub/page.md: kept as a proposal"),
        "{finished}"
    );
    wiki(&mut provider, &host, &seen, json!({ "reject": run }));
    assert_eq!(
        fs::read_to_string(root.join("wiki/sub/page.md")).unwrap(),
        mine
    );
}
