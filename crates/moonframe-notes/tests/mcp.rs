//! `commonplace mcp` on the fixture vault (`tests/fixtures/vault`), copied
//! to a temporary folder for each test: the protocol, every read tool, and
//! the ownership rules on writes (VAULT.md, section 3).

#![cfg(feature = "history")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    moonframe_notes::{Vault, mcp::Server},
    serde_json::{Value, json},
    std::{fs, path::Path},
    tempfile::TempDir,
};

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn server() -> (TempDir, Server) {
    let temp = tempfile::tempdir().unwrap();
    copy(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/vault"),
        temp.path(),
    );
    let index = temp.path().with_extension("index.sqlite");
    let vault = Vault::open_with_index(temp.path(), &index).unwrap();
    (temp, Server::new(vault))
}

/// Calls `tool`: its JSON answer, or its error text.
fn call(server: &mut Server, tool: &str, args: Value) -> Result<Value, String> {
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": { "name": tool, "arguments": args },
    });
    let answer = server.answer(&request.to_string()).unwrap();
    let result = &answer["result"];
    let text = result["content"][0]["text"].as_str().unwrap().to_string();
    if result["isError"] == json!(true) {
        Err(text)
    } else {
        Ok(serde_json::from_str(&text).unwrap())
    }
}

fn paths(rows: &Value) -> Vec<String> {
    let mut out: Vec<String> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["path"].as_str().unwrap().to_string())
        .collect();
    out.sort();
    out
}

fn read(temp: &TempDir, path: &str) -> String {
    fs::read_to_string(temp.path().join(path)).unwrap()
}

#[test]
fn speaks_the_protocol() {
    let (_temp, mut server) = server();
    let init = server
        .answer(r#"{"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-03-26"}}"#)
        .unwrap();
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], "commonplace");
    // A notification gets no answer.
    assert!(
        server
            .answer(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
            .is_none()
    );
    let list = server
        .answer(r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#)
        .unwrap();
    let mut names: Vec<&str> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    names.sort_unstable();
    for tool in [
        "backlinks",
        "lint",
        "propose_edit",
        "query",
        "read",
        "search",
        "tasks",
        "write",
    ] {
        assert!(names.contains(&tool), "{tool} missing from {names:?}");
    }
    let unknown = server
        .answer(r#"{"jsonrpc":"2.0","id":2,"method":"nope"}"#)
        .unwrap();
    assert_eq!(unknown["error"]["code"], -32601);
    assert_eq!(server.answer("not json").unwrap()["error"]["code"], -32700);
    assert!(call(&mut server, "nope", json!({})).is_err());
}

#[test]
fn serves_lines_from_a_stream() {
    let (_temp, mut server) = server();
    let input = concat!(
        r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#,
        "\n\n",
        r#"{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"search","arguments":{"query":"ebbinghaus"}}}"#,
        "\n"
    );
    let mut output = Vec::new();
    server.serve(input.as_bytes(), &mut output).unwrap();
    let lines: Vec<Value> = String::from_utf8(output)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[1]["id"], 2);
    assert!(
        lines[1]["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("wiki/Forgetting curve.md")
    );
}

#[test]
fn searches_reads_and_follows_links() {
    let (_temp, mut server) = server();
    let hits = call(&mut server, "search", json!({ "query": "cramming" })).unwrap();
    assert_eq!(paths(&hits), ["notes/Spaced repetition.md"]);
    let filtered = call(
        &mut server,
        "search",
        json!({ "query": "path:wiki/ spacing" }),
    )
    .unwrap();
    assert_eq!(paths(&filtered), ["wiki/Desirable difficulties.md"]);

    // By alias, as a link writes it.
    let note = call(&mut server, "read", json!({ "path": "[[SRS]]" })).unwrap();
    assert_eq!(note["path"], "notes/Spaced repetition.md");
    assert_eq!(note["owner"], "human");
    assert_eq!(note["may_write"], false);
    assert_eq!(note["hash"].as_str().unwrap().len(), 64);
    assert!(
        note["text"]
            .as_str()
            .unwrap()
            .contains("# Spaced repetition")
    );
    assert_eq!(note["info"]["kind"], "concept");
    let wiki = call(
        &mut server,
        "read",
        json!({ "path": "wiki/Forgetting curve.md" }),
    )
    .unwrap();
    assert_eq!(
        (wiki["owner"].as_str(), wiki["may_write"].as_bool()),
        (Some("llm"), Some(true))
    );
    assert!(call(&mut server, "read", json!({ "path": "Nowhere" })).is_err());
    assert!(call(&mut server, "read", json!({ "path": "../outside.md" })).is_err());

    let back = call(
        &mut server,
        "backlinks",
        json!({ "path": "Forgetting curve" }),
    )
    .unwrap();
    assert_eq!(back["path"], "wiki/Forgetting curve.md");
    assert!(paths(&back["backlinks"]).contains(&"notes/Spaced repetition.md".to_string()));
    assert!(paths(&back["backlinks"]).contains(&"wiki/Desirable difficulties.md".to_string()));
}

#[test]
fn queries_by_type_tag_and_property() {
    let (_temp, mut server) = server();
    let concepts = call(&mut server, "query", json!({ "type": "Concept" })).unwrap();
    assert_eq!(paths(&concepts), [
        "notes/Spaced repetition.md",
        "wiki/Forgetting curve.md"
    ]);
    let wiki_concepts = call(
        &mut server,
        "query",
        json!({ "type": "concept", "folder": "wiki" }),
    )
    .unwrap();
    assert_eq!(paths(&wiki_concepts), ["wiki/Forgetting curve.md"]);
    // `learning` matches `learning/methods` too; the note has both.
    let tagged = call(&mut server, "query", json!({ "tag": "#learning" })).unwrap();
    assert_eq!(paths(&tagged), ["notes/Spaced repetition.md"]);
    let nested = call(&mut server, "query", json!({ "tag": "rituals" })).unwrap();
    assert_eq!(paths(&nested), ["notes/Café ☕.md"]);
    let sourced = call(&mut server, "query", json!({ "property": "source" })).unwrap();
    assert!(paths(&sourced).contains(&"raw/Make It Stick.md".to_string()));
    let exact = call(
        &mut server,
        "query",
        json!({ "property": "source", "value": "https://example.com/make-it-stick" }),
    )
    .unwrap();
    assert_eq!(paths(&exact), ["raw/Make It Stick.md"]);
    // A list property matches by any of its items.
    let alias = call(
        &mut server,
        "query",
        json!({ "property": "aliases", "value": "srs" }),
    )
    .unwrap();
    assert_eq!(paths(&alias), ["notes/Spaced repetition.md"]);
    // No filter: what there is to filter by.
    let overview = call(&mut server, "query", json!({})).unwrap();
    assert!(
        overview["types"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["kind"] == "concept")
    );
    assert!(
        overview["tags"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["tag"] == "learning")
    );
}

#[test]
fn lists_tasks_and_lints() {
    let (_temp, mut server) = server();
    let open = call(&mut server, "tasks", json!({})).unwrap();
    let texts: Vec<&str> = open
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, ["import my old Bear notes"]);
    let all = call(&mut server, "tasks", json!({ "done": true })).unwrap();
    assert_eq!(all.as_array().unwrap().len(), 2);

    let lint = call(&mut server, "lint", json!({})).unwrap();
    let unresolved: Vec<&str> = lint["unresolved"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["target"].as_str().unwrap())
        .collect();
    assert!(unresolved.contains(&"Hermann Ebbinghaus"), "{unresolved:?}");
    let ambiguous = &lint["ambiguous"][0];
    assert_eq!(ambiguous["title"], "Duplicate");
    assert_eq!(
        ambiguous["paths"],
        json!(["notes/Duplicate.md", "wiki/Duplicate.md"])
    );
    // Orphans default to the wiki; every orphan listed is under it.
    assert!(
        paths(&lint["orphans"])
            .iter()
            .all(|p| p.starts_with("wiki/"))
    );
    let everywhere = call(&mut server, "lint", json!({ "folder": "" })).unwrap();
    assert!(paths(&everywhere["orphans"]).contains(&"inbox.md".to_string()));
}

#[test]
fn writes_the_agents_own_notes() {
    let (temp, mut server) = server();
    // A new wiki page gets an id and lands in history as the assistant's.
    let made = call(
        &mut server,
        "write",
        json!({ "path": "wiki/Hermann Ebbinghaus.md", "text": "Measured the [[Forgetting curve]].\n" }),
    )
    .unwrap();
    assert_eq!(made["saved"], "created");
    let text = read(&temp, "wiki/Hermann Ebbinghaus.md");
    assert!(text.starts_with("---\nid: ") && text.contains("[[Forgetting curve]]"));
    let found = call(&mut server, "search", json!({ "query": "measured" })).unwrap();
    assert!(paths(&found).contains(&"wiki/Hermann Ebbinghaus.md".to_string()));
    let history = server
        .vault()
        .node_history("wiki/Hermann Ebbinghaus.md", 5, None)
        .unwrap();
    assert_eq!(
        serde_json::to_value(&history[0]).unwrap()["actor"],
        "assistant"
    );

    // An existing page needs the hash read gave.
    let page = "wiki/Hermann Ebbinghaus.md";
    let refused = call(&mut server, "write", json!({ "path": page, "text": "x" })).unwrap_err();
    assert!(refused.contains("hash"), "{refused}");
    let seen = call(&mut server, "read", json!({ "path": page })).unwrap();
    let edit = seen["text"]
        .as_str()
        .unwrap()
        .replace("Measured the", "Measured and named the");
    let wrote = call(
        &mut server,
        "write",
        json!({ "path": page, "text": edit, "hash": seen["hash"], "message": "lint: name the curve" }),
    )
    .unwrap();
    assert_eq!(wrote["saved"], "written");
    assert_eq!(read(&temp, page), edit);

    // Appending to the log needs no hash.
    call(
        &mut server,
        "write",
        json!({ "path": "log.md", "append": true, "text": "\n## [2026-12-21] lint | Ebbinghaus\nAdded [[Hermann Ebbinghaus]].\n" }),
    )
    .unwrap();
    let log = read(&temp, "log.md");
    assert!(log.starts_with("# Log\n") && log.ends_with("Added [[Hermann Ebbinghaus]].\n"));

    // A new source may be added to raw/, once.
    let source = json!({ "path": "raw/Ebbinghaus 1885.md", "text": "Über das Gedächtnis.\n" });
    assert_eq!(
        call(&mut server, "write", source.clone()).unwrap()["saved"],
        "created"
    );
    let again = call(
        &mut server,
        "write",
        json!({ "path": "raw/Ebbinghaus 1885.md", "text": "x", "append": true }),
    );
    assert!(again.unwrap_err().contains("source"));
}

#[test]
fn merges_a_write_with_edits_made_since_the_read() {
    let (temp, mut server) = server();
    let page = "wiki/Retrieval practice.md";
    call(
        &mut server,
        "write",
        json!({ "path": page, "text": "Testing yourself beats re-reading.\n" }),
    )
    .unwrap();
    let seen = call(&mut server, "read", json!({ "path": page })).unwrap();
    let original = seen["text"].as_str().unwrap().to_string();
    // The person adds a paragraph of their own meanwhile.
    let theirs = format!("{original}\nTheir aside.\n");
    fs::write(temp.path().join(page), &theirs).unwrap();
    let mine = original.replace(
        "beats re-reading",
        "beats re-reading, see [[Forgetting curve]]",
    );
    let wrote = call(
        &mut server,
        "write",
        json!({ "path": page, "text": mine, "hash": seen["hash"] }),
    )
    .unwrap();
    assert_eq!(wrote["saved"], "merged");
    let merged = read(&temp, page);
    assert!(
        merged.contains("[[Forgetting curve]]") && merged.ends_with("Their aside.\n"),
        "{merged}"
    );
    // A hash nobody served is refused rather than guessed at.
    let stale = call(
        &mut server,
        "write",
        json!({ "path": page, "text": "gone", "hash": "0".repeat(64) }),
    )
    .unwrap_err();
    assert!(stale.contains("read it again"), "{stale}");
}

#[test]
fn never_writes_the_persons_notes() {
    let (temp, mut server) = server();
    for path in [
        "notes/Spaced repetition.md",
        "inbox.md",
        "journal/2026-11-10.md",
        "notes/New idea.md",
    ] {
        let before = fs::read_to_string(temp.path().join(path)).ok();
        let refused = call(
            &mut server,
            "write",
            json!({ "path": path, "text": "rewritten", "append": true }),
        )
        .unwrap_err();
        assert!(refused.contains("propose_edit"), "{path}: {refused}");
        assert_eq!(fs::read_to_string(temp.path().join(path)).ok(), before);
    }
    // An existing source never changes.
    let refused = call(
        &mut server,
        "write",
        json!({ "path": "raw/Make It Stick.md", "text": "x", "append": true }),
    )
    .unwrap_err();
    assert!(refused.contains("source"), "{refused}");
    // `owner: human` in a wiki page's frontmatter makes it the person's.
    let page = "wiki/Kept.md";
    fs::write(temp.path().join(page), "---\nowner: human\n---\nMine.\n").unwrap();
    let refused = call(
        &mut server,
        "write",
        json!({ "path": page, "text": "x", "append": true }),
    );
    assert!(refused.unwrap_err().contains("propose_edit"));
    // And `owner: llm` in a note hands it to the agent.
    let handed = "notes/Handed over.md";
    fs::write(temp.path().join(handed), "---\nowner: llm\n---\nYours.\n").unwrap();
    call(
        &mut server,
        "write",
        json!({ "path": handed, "text": "More.\n", "append": true }),
    )
    .unwrap();
    assert!(read(&temp, handed).ends_with("Yours.\nMore.\n"));
}

#[test]
fn refuses_to_rewrite_what_the_person_wrote_in_a_wiki_page() {
    let (temp, mut server) = server();
    // What the vault held before its history began is the person's.
    let old = "wiki/Desirable difficulties.md";
    let seen = call(&mut server, "read", json!({ "path": old })).unwrap();
    let refused = call(
        &mut server,
        "write",
        json!({ "path": old, "text": "Rewritten.\n", "hash": seen["hash"] }),
    )
    .unwrap_err();
    assert!(refused.contains("locked"), "{refused}");
    // Adding to it is fine.
    call(
        &mut server,
        "write",
        json!({ "path": old, "text": "\nAlso: [[Retrieval practice]].\n", "append": true }),
    )
    .unwrap();

    let page = "wiki/Desirable difficulties.md";
    // The person adds a block of their own to the agent's page.
    let theirs =
        "Spacing, interleaving, testing. Back to [[Forgetting curve]].\n\nMy own take. ^mine\n";
    fs::write(temp.path().join(page), theirs).unwrap();
    let seen = call(&mut server, "read", json!({ "path": page })).unwrap();
    let dropped = call(
        &mut server,
        "write",
        json!({ "path": page, "text": "Spacing only.\n", "hash": seen["hash"] }),
    )
    .unwrap_err();
    assert!(dropped.contains("locked"), "{dropped}");
    assert_eq!(read(&temp, page), theirs);
}

#[test]
fn proposes_edits_to_the_persons_notes() {
    let (temp, mut server) = server();
    let note = "notes/Spaced repetition.md";
    let seen = call(&mut server, "read", json!({ "path": note })).unwrap();
    let original = seen["text"].as_str().unwrap().to_string();
    let proposed = original.replace(
        "- cards from every book",
        "- cards from every book\n- see [[Hermann Ebbinghaus]]",
    );
    let answer = call(
        &mut server,
        "propose_edit",
        json!({ "path": note, "text": proposed, "reason": "link the new wiki page", "hash": seen["hash"] }),
    )
    .unwrap();
    let id = answer["id"].as_str().unwrap().to_string();
    // The note is untouched until the person accepts.
    assert_eq!(read(&temp, note), original);
    let pending = server.vault().proposals(None).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(
        (pending[0].path.as_str(), pending[0].by.as_str()),
        (note, "assistant")
    );
    assert_eq!(pending[0].base.as_deref(), Some(original.as_str()));

    // A new page of the agent's own is made with write, and an existing
    // note needs the hash it was read at.
    let own = call(
        &mut server,
        "propose_edit",
        json!({ "path": "wiki/Brand new.md", "text": "x", "reason": "r" }),
    );
    assert!(own.unwrap_err().contains("write"));
    let blind = call(
        &mut server,
        "propose_edit",
        json!({ "path": note, "text": "x", "reason": "r" }),
    );
    assert!(blind.unwrap_err().contains("hash"));
    let same = call(
        &mut server,
        "propose_edit",
        json!({ "path": note, "text": original, "reason": "r", "hash": seen["hash"] }),
    );
    assert!(same.is_err());
    // A new note of the person's can be proposed too.
    call(
        &mut server,
        "propose_edit",
        json!({ "path": "notes/Ebbinghaus reading list.md", "text": "- [[Hermann Ebbinghaus]]\n", "reason": "start a list" }),
    )
    .unwrap();
    assert!(
        !temp
            .path()
            .join("notes/Ebbinghaus reading list.md")
            .exists()
    );

    // Accepting merges with what the person changed meanwhile.
    let edited = original.replace("beats cramming", "beats cramming (mostly)");
    fs::write(temp.path().join(note), &edited).unwrap();
    let mut vault =
        Vault::open_with_index(temp.path(), &temp.path().with_extension("index.sqlite")).unwrap();
    vault.accept_proposal(&id, "test").unwrap();
    let now = read(&temp, note);
    assert!(
        now.contains("(mostly)") && now.contains("[[Hermann Ebbinghaus]]"),
        "{now}"
    );
    let rest = vault.proposals(None).unwrap();
    assert_eq!(rest.len(), 1);
    vault.reject_proposal(&rest[0].id).unwrap();
    assert!(vault.proposals(None).unwrap().is_empty());
    assert!(
        !temp
            .path()
            .join("notes/Ebbinghaus reading list.md")
            .exists()
    );
}

#[test]
fn groups_proposals_by_run() {
    let (temp, mut server) = server();
    let propose = |server: &mut Server, path: &str, add: &str, run: Option<&str>| {
        let seen = call(server, "read", json!({ "path": path })).unwrap();
        let text = format!("{}{add}\n", seen["text"].as_str().unwrap());
        let mut args = json!({ "path": path, "text": text, "reason": "r", "hash": seen["hash"] });
        if let Some(run) = run {
            args["run"] = json!(run);
        }
        call(server, "propose_edit", args).unwrap()
    };
    let first = propose(&mut server, "inbox.md", "- from run a", Some("run-a"));
    assert_eq!(first["run"], "run-a");
    propose(
        &mut server,
        "notes/Duplicate.md",
        "From run a too.",
        Some("run-a"),
    );
    propose(
        &mut server,
        "notes/Anki workflow.md",
        "From run b.",
        Some("run-b"),
    );
    propose(&mut server, "notes/Café ☕.md", "On its own.", None);
    assert!(temp.path().join(".commonplace/proposals/run-a").is_dir());
    let bad = call(
        &mut server,
        "propose_edit",
        json!({ "path": "inbox.md", "text": "x", "reason": "r", "run": "../out" }),
    );
    assert!(bad.is_err());

    let mut vault =
        Vault::open_with_index(temp.path(), &temp.path().with_extension("index.sqlite")).unwrap();
    assert_eq!(vault.proposals(None).unwrap().len(), 4);
    let run_a = vault.proposals(Some("run-a")).unwrap();
    assert_eq!(run_a.len(), 2);
    assert!(
        run_a
            .iter()
            .all(|p| p.run.as_deref() == Some("run-a") && p.by == "assistant")
    );
    // Only what the person reviewed is accepted: a proposal the run gains
    // after the review stays pending.
    let reviewed: Vec<&str> = run_a.iter().map(|p| p.id.as_str()).collect();
    let late = propose(
        &mut server,
        "notes/Duplicate.md",
        "Added after the review.",
        Some("run-a"),
    );
    let applied = vault.accept_run("run-a", &reviewed, "test").unwrap();
    assert_eq!(applied.len(), 2);
    let pending = vault.proposals(Some("run-a")).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].id, late["id"].as_str().unwrap());
    vault.reject_run("run-a").unwrap();
    assert!(read(&temp, "inbox.md").ends_with("- from run a\n"));
    assert!(read(&temp, "notes/Duplicate.md").ends_with("From run a too.\n"));
    // The run's folder goes once it is empty.
    assert!(!temp.path().join(".commonplace/proposals/run-a").exists());
    assert_eq!(vault.reject_run("run-b").unwrap().len(), 1);
    assert!(!read(&temp, "notes/Anki workflow.md").contains("From run b."));
    let rest = vault.proposals(None).unwrap();
    assert_eq!((rest.len(), rest[0].run.clone()), (1, None));
}

#[test]
fn refuses_paths_and_messages_that_would_slip_past_the_rules() {
    let (temp, mut server) = server();
    // A source stays a source whatever its frontmatter says.
    fs::write(
        temp.path().join("raw/Claimed.md"),
        "---\nowner: llm\n---\nSource.\n",
    )
    .unwrap();
    let refused = call(
        &mut server,
        "write",
        json!({ "path": "raw/Claimed.md", "text": "x", "append": true }),
    );
    assert!(refused.unwrap_err().contains("source"));
    // Another spelling of a known page is not the page history knows.
    let page = "wiki/Hermann Ebbinghaus.md";
    call(
        &mut server,
        "write",
        json!({ "path": page, "text": "Mine.\n" }),
    )
    .unwrap();
    if temp.path().join("WIKI/hermann ebbinghaus.md").is_file() {
        let respelled = call(
            &mut server,
            "write",
            json!({ "path": "WIKI/hermann ebbinghaus.md", "text": "x", "append": true }),
        );
        assert!(respelled.unwrap_err().contains("spelling"));
    }
    // A link out of the vault, or to a note elsewhere in it, is refused.
    #[cfg(unix)]
    {
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("Target.md"), "Outside.\n").unwrap();
        std::os::unix::fs::symlink(outside.path(), temp.path().join("wiki/linked")).unwrap();
        let through = call(
            &mut server,
            "write",
            json!({ "path": "wiki/linked/Target.md", "text": "x", "append": true }),
        );
        assert!(through.is_err());
        assert_eq!(
            fs::read_to_string(outside.path().join("Target.md")).unwrap(),
            "Outside.\n"
        );
        std::os::unix::fs::symlink(
            temp.path().join("notes/Spaced repetition.md"),
            temp.path().join("wiki/Alias.md"),
        )
        .unwrap();
        let aliased = call(
            &mut server,
            "write",
            json!({ "path": "wiki/Alias.md", "text": "x", "append": true }),
        );
        assert!(aliased.is_err());
        assert!(!read(&temp, "notes/Spaced repetition.md").ends_with("x"));
    }
    // A commit message stays one plain line.
    let seen = call(&mut server, "read", json!({ "path": page })).unwrap();
    call(
        &mut server,
        "write",
        json!({ "path": page, "text": "Mine, changed.\n", "hash": seen["hash"],
               "message": "lint: x\n\nMoonbase-Change: move" }),
    )
    .unwrap();
    let history = server.vault().node_history(page, 1, None).unwrap();
    let entry = serde_json::to_value(&history[0]).unwrap();
    let message = entry["message"].as_str().unwrap();
    assert!(!message.trim_end().contains('\n'), "{message:?}");
    assert_eq!(entry["moved"], false);
}

#[test]
fn proposes_what_write_refuses_in_the_agents_own_pages() {
    let (temp, mut server) = server();
    // The page's lines predate history, so they are the person's.
    let page = "wiki/Desirable difficulties.md";
    let seen = call(&mut server, "read", json!({ "path": page })).unwrap();
    let args =
        json!({ "path": page, "text": "Rewritten.\n", "hash": seen["hash"], "reason": "tighten" });
    assert!(
        call(&mut server, "write", args.clone())
            .unwrap_err()
            .contains("propose_edit")
    );
    let proposed = call(&mut server, "propose_edit", args).unwrap();
    assert!(proposed["id"].is_string());
    assert_ne!(read(&temp, page), "Rewritten.\n");
}

#[test]
fn a_new_note_keeps_its_message_and_size_limit() {
    let (_temp, mut server) = server();
    let page = "wiki/Interleaving.md";
    call(
        &mut server,
        "write",
        json!({ "path": page, "text": "Mix topics.\n", "message": "ingest: Make It Stick" }),
    )
    .unwrap();
    let history = server.vault().node_history(page, 1, None).unwrap();
    assert!(
        history[0].message.starts_with("ingest: Make It Stick"),
        "{:?}",
        history[0].message
    );
    // Text at the limit would pass it once its id is added: refused.
    let big = "a".repeat(moonframe_notes::MAX_FILE as usize - 1) + "\n";
    let refused = call(
        &mut server,
        "write",
        json!({ "path": "wiki/Huge.md", "text": big }),
    );
    assert!(refused.is_err());
    assert!(call(&mut server, "read", json!({ "path": "wiki/Huge.md" })).is_err());
}

#[cfg(unix)]
#[test]
fn links_never_lead_writes_or_proposals_out_of_the_vault() {
    let (temp, mut server) = server();
    let outside = tempfile::tempdir().unwrap();
    // A new note under a linked folder.
    std::os::unix::fs::symlink(outside.path(), temp.path().join("wiki/out")).unwrap();
    let made = call(
        &mut server,
        "write",
        json!({ "path": "wiki/out/New.md", "text": "x\n" }),
    );
    assert!(made.is_err());
    assert!(!outside.path().join("New.md").exists());
    // A run folder that is a link.
    let proposals = temp.path().join(".commonplace/proposals");
    fs::create_dir_all(&proposals).unwrap();
    std::os::unix::fs::symlink(outside.path(), proposals.join("leak")).unwrap();
    let seen = call(&mut server, "read", json!({ "path": "inbox.md" })).unwrap();
    let leaked = call(
        &mut server,
        "propose_edit",
        json!({ "path": "inbox.md", "text": "x\n", "reason": "r", "hash": seen["hash"], "run": "leak" }),
    );
    assert!(leaked.is_err());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
    assert!(server.vault().proposals(Some("leak")).is_err());
}

#[test]
fn a_note_history_leaves_out_is_not_judged() {
    let (temp, mut server) = server();
    // An ignored page is never in history: whose words it holds is unknown.
    fs::write(temp.path().join(".gitignore"), "wiki/Private.md\n").unwrap();
    fs::write(temp.path().join("wiki/Private.md"), "Someone's words.\n").unwrap();
    let seen = call(&mut server, "read", json!({ "path": "wiki/Private.md" })).unwrap();
    let refused = call(
        &mut server,
        "write",
        json!({ "path": "wiki/Private.md", "text": "Gone.\n", "hash": seen["hash"] }),
    );
    assert!(refused.unwrap_err().contains("history"));
    assert_eq!(read(&temp, "wiki/Private.md"), "Someone's words.\n");
}

#[test]
fn a_proposal_made_from_an_old_read_keeps_the_persons_later_edit() {
    let (temp, mut server) = server();
    let note = "notes/Spaced repetition.md";
    let seen = call(&mut server, "read", json!({ "path": note })).unwrap();
    let original = seen["text"].as_str().unwrap().to_string();
    // The person edits the note between the agent's read and its proposal.
    let theirs = original.replace("beats cramming", "beats cramming (mostly)");
    fs::write(temp.path().join(note), &theirs).unwrap();
    let proposed = original.replace(
        "- cards from every book",
        "- cards from every book\n- one per idea",
    );
    let answer = call(
        &mut server,
        "propose_edit",
        json!({ "path": note, "text": proposed, "reason": "r", "hash": seen["hash"] }),
    )
    .unwrap();
    let pending = server.vault().proposals(None).unwrap();
    assert_eq!(pending[0].base.as_deref(), Some(original.as_str()));
    let mut vault =
        Vault::open_with_index(temp.path(), &temp.path().with_extension("index.sqlite")).unwrap();
    vault
        .accept_proposal(answer["id"].as_str().unwrap(), "test")
        .unwrap();
    let now = read(&temp, note);
    assert!(
        now.contains("(mostly)") && now.contains("- one per idea"),
        "{now}"
    );
}

#[test]
fn proposals_are_bounded_like_notes() {
    let (temp, mut server) = server();
    let seen = call(&mut server, "read", json!({ "path": "inbox.md" })).unwrap();
    let huge = "a".repeat(moonframe_notes::MAX_FILE as usize + 1);
    let refused = call(
        &mut server,
        "propose_edit",
        json!({ "path": "inbox.md", "text": huge, "reason": "r", "hash": seen["hash"] }),
    );
    assert!(refused.unwrap_err().contains("larger"));
    // A long reason is cut short, never a reason to lose the proposal.
    let long_reason = call(
        &mut server,
        "propose_edit",
        json!({ "path": "inbox.md", "text": "x\n", "reason": "r".repeat(5000), "hash": seen["hash"] }),
    )
    .unwrap();
    let kept = server.vault().proposals(None).unwrap();
    assert_eq!(kept.len(), 1);
    assert!(kept[0].reason.len() <= 4096 && kept[0].reason.ends_with('…'));
    // Accepting refuses a note the merge would push past the limit.
    let original = seen["text"].as_str().unwrap().to_string();
    let near = moonframe_notes::MAX_FILE as usize - original.len() - 16;
    let grown = format!("{original}{}\n", "b".repeat(near));
    let mine = call(
        &mut server,
        "propose_edit",
        json!({ "path": "inbox.md", "text": grown, "reason": "grow", "hash": seen["hash"] }),
    )
    .unwrap();
    fs::write(
        temp.path().join("inbox.md"),
        format!("{}{original}", "c\n".repeat(64)),
    )
    .unwrap();
    let mut vault =
        Vault::open_with_index(temp.path(), &temp.path().with_extension("index.sqlite")).unwrap();
    let refused = vault.accept_proposal(mine["id"].as_str().unwrap(), "t");
    assert!(refused.unwrap_err().to_string().contains("larger"));
    assert!(read(&temp, "inbox.md").len() < 1024);
    vault
        .reject_proposal(long_reason["id"].as_str().unwrap())
        .unwrap();
    vault.reject_proposal(mine["id"].as_str().unwrap()).unwrap();
    // One planted on disk past the limit is never listed, so never applied.
    let dir = temp.path().join(".commonplace/proposals/planted");
    fs::create_dir_all(&dir).unwrap();
    let planted = json!({
        "id": "01PLANTED", "run": "planted", "path": "inbox.md", "reason": "r", "by": "assistant",
        "created": "2026-12-22T00:00:00Z", "base": null,
        "text": "a".repeat(moonframe_notes::MAX_FILE as usize + 1),
    });
    fs::write(dir.join("01PLANTED.json"), planted.to_string()).unwrap();
    assert!(
        server
            .vault()
            .proposals(Some("planted"))
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_journal_skips_only_the_snapshot_history_began_with() {
    let (temp, mut server) = server();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    // An agent's commit through the engine itself, borrowing the snapshot's
    // message, is still that day's work.
    let mut vault =
        Vault::open_with_index(temp.path(), &temp.path().with_extension("index.sqlite")).unwrap();
    vault
        .create_as(
            "wiki/Spacing.md",
            "Space it out.\n",
            moonframe_notes::Actor::Assistant,
        )
        .unwrap();
    let text = vault.read("wiki/Spacing.md").unwrap();
    vault
        .write_as(
            "wiki/Spacing.md",
            &format!("{text}More.\n"),
            Some(&text),
            "t",
            moonframe_notes::Actor::Assistant,
            "Initialize vault history",
        )
        .unwrap();
    // And through the MCP server, which never passes that message on.
    call(
        &mut server,
        "write",
        json!({ "path": "wiki/Masked too.md", "text": "x\n", "message": "Initialize vault history" }),
    )
    .unwrap();
    let points = vault.day_summary(&today).unwrap().points.join("\n");
    assert!(
        points.contains("[[Spacing]]") && points.contains("[[Masked too]]"),
        "{points}"
    );
    // The fixture's notes came in with the snapshot: not that day's work.
    assert!(!points.contains("[[Forgetting curve]]"), "{points}");
}

#[test]
fn writes_notes_only_never_a_briefings_html() {
    let (temp, mut server) = server();
    for tool in ["write", "propose_edit"] {
        let refused = call(
            &mut server,
            tool,
            json!({ "path": "briefings/b.html", "text": "<p>x</p>", "reason": "r" }),
        )
        .unwrap_err();
        assert!(refused.contains("not a note"), "{tool}: {refused}");
    }
    assert!(!temp.path().join("vault/briefings/b.html").exists());
    assert!(!temp.path().join("briefings/b.html").exists());
}
