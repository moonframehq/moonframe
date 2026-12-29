//! Live blocks driven as note-page drives them: a block's queries answered
//! and answered again as the vault changes, its writes, and which blocks run.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{
        super::tests::{ask, host_with, last, started, view, wait_ready},
        trust::fences,
        *,
    },
    crate::provider::Provider,
    moonframe_providers::{Handle, Native as _},
};

/// Where note-page's blocks ask from: the component the workspace drew.
const PAGE: &str = "workspace/note-page#workspace";
const STOCK: &str = "notes/Live blocks.md";

fn live(seen: &super::super::tests::Seen, block: &str, name: &str) -> Option<Value> {
    last(seen, PAGE, |msg| {
        msg["live"] == block && msg["view"] == name
    })
    .map(|msg| msg["data"].clone())
}

fn answers(seen: &super::super::tests::Seen, block: &str) -> usize {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|(to, msg)| to == PAGE && msg["live"] == block)
        .count()
}

#[test]
fn fences_are_the_closed_commonplace_ones_in_order() {
    let text = "intro\n```commonplace\nreturn 1\n```\n\n```luau\n```commonplace\n```\n   ```commonplace\nreturn 2\n  ```\n```commonplace\nnever closed\n";
    assert_eq!(fences(text), ["return 1\n", "return 2\n"]);
    assert_eq!(fences(include_str!("../starter/Live blocks.md")).len(), 3);
}

#[test]
fn a_task_line_is_found_and_only_a_task_line() {
    assert_eq!(task_marker("- [ ] a\n"), Some(("- ", " a\n")));
    assert_eq!(task_marker("  * [x] b"), Some(("  * ", " b")));
    assert_eq!(task_marker("12. [X] c"), Some(("12. ", " c")));
    assert_eq!(task_marker("- plain"), None);
    assert_eq!(task_marker("[ ] no bullet"), None);
}

#[test]
fn a_blocks_queries_are_answered_now_and_as_the_vault_changes() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = started(&root);
    let watch = |provider: &mut Provider, block: &str, queries: Value| {
        ask(
            provider,
            &host,
            PAGE,
            json!({ "live": { "block": block, "note": STOCK, "watch": queries } }),
        );
    };
    watch(
        &mut provider,
        "b1",
        json!({ "books": { "kind": "query", "type": "book" } }),
    );
    let books = live(&seen, "b1", "books").unwrap();
    let rows = books["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 2, "{books}");
    let piranesi = rows.iter().find(|row| row["title"] == "Piranesi").unwrap();
    assert_eq!(piranesi["props"]["author"], "Susanna Clarke");
    assert_eq!(piranesi["props"]["status"], "reading");
    assert!(
        piranesi.get("text").is_none(),
        "no note text reaches a block"
    );

    // A write from the block, through its mod, reaches it again; nothing
    // else changed, so no other block hears anything.
    watch(&mut provider, "b3", json!({ "tags": { "kind": "tags" } }));
    let tags_before = answers(&seen, "b3");
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "set_prop": { "path": "notes/Piranesi.md", "key": "status", "value": "read" }, "id": "s" }),
    );
    let books = live(&seen, "b1", "books").unwrap();
    let piranesi = books["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["title"] == "Piranesi")
        .unwrap()
        .clone();
    assert_eq!(piranesi["props"]["status"], "read");
    assert_eq!(
        answers(&seen, "b3"),
        tags_before,
        "unchanged answers are not sent"
    );

    // Ticking a task from the open-tasks block.
    watch(&mut provider, "b2", json!({ "open": { "kind": "tasks" } }));
    let open = live(&seen, "b2", "open").unwrap();
    let task = open["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == STOCK)
        .unwrap()
        .clone();
    // A stale text is refused rather than ticking whatever is there now.
    let stale = json!({ "task": { "path": STOCK, "line": task["line"], "text": "something else" }, "id": "t0" });
    ask(&mut provider, &host, "workspace", stale);
    assert_eq!(
        last(&seen, "workspace", |msg| msg["reply"] == "t0").unwrap()["ok"],
        false
    );
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "task": { "path": STOCK, "line": task["line"], "text": task["text"], "done": true }, "id": "t" }),
    );
    let ticked = last(&seen, "workspace", |msg| msg["reply"] == "t").unwrap();
    assert_eq!(ticked["ok"], true, "{ticked}");
    let text = provider.vault.as_ref().unwrap().read(STOCK).unwrap();
    assert!(text.contains("- [x] Tick this task"), "{text}");
    let open = live(&seen, "b2", "open").unwrap();
    assert!(
        open["rows"]
            .as_array()
            .unwrap()
            .iter()
            .all(|row| row["path"] != STOCK),
        "{open}"
    );

    // Bounded: too many queries are refused; an unknown kind answers why.
    let many: Map<String, Value> = (0..=MAX_QUERIES)
        .map(|n| (format!("q{n}"), json!({ "kind": "types" })))
        .collect();
    watch(&mut provider, "b4", Value::Object(many));
    assert!(
        last(&seen, PAGE, |msg| msg["live"] == "b4"
            && msg["error"].is_string())
        .is_some()
    );
    watch(&mut provider, "b5", json!({ "x": { "kind": "files" } }));
    assert!(live(&seen, "b5", "x").unwrap()["error"].is_string());

    // An empty watch stops the block: a change no longer reaches it.
    watch(&mut provider, "b1", json!({}));
    let before = answers(&seen, "b1");
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "set_prop": { "path": "notes/Piranesi.md", "key": "status", "value": "reading" }, "id": "s2" }),
    );
    assert_eq!(answers(&seen, "b1"), before);
}

#[test]
fn a_host_keeps_a_bounded_number_of_blocks() {
    let mut live = Live::default();
    for n in 0..=MAX_BLOCKS {
        live.watch(
            "workspace",
            &json!({ "block": format!("b{n}"), "watch": { "t": { "kind": "types" } } }),
        )
        .unwrap();
    }
    live.watch(
        "chat",
        &json!({ "block": "b0", "watch": { "t": { "kind": "types" } } }),
    )
    .unwrap();
    assert_eq!(live.blocks.len(), MAX_BLOCKS + 1);
    assert!(
        !live
            .blocks
            .contains_key(&("workspace".to_string(), "b0".to_string())),
        "the one asked of longest ago went"
    );
}

/// A page shows one note: blocks for the note it left stop, whether a
/// block of another note asks or the mod's note view moves or stops, so
/// nothing hidden is answered after a change.
#[test]
fn blocks_of_a_note_left_behind_stop() {
    let mut live = Live::default();
    let types = json!({ "t": { "kind": "types" } });
    let ask = |live: &mut Live, owner: &str, block: &str, note: &str| {
        live.watch(
            owner,
            &json!({ "block": block, "note": note, "watch": types }),
        )
        .unwrap();
    };
    let has = |live: &Live, owner: &str, block: &str| {
        live.blocks
            .contains_key(&(owner.to_string(), block.to_string()))
    };
    ask(&mut live, PAGE, "a1", "notes/A.md");
    ask(&mut live, PAGE, "a2", "notes/A.md");
    ask(&mut live, "chat", "w", "notes/A.md");
    ask(&mut live, PAGE, "b1", "notes/B.md");
    assert!(!has(&live, PAGE, "a1") && !has(&live, PAGE, "a2"));
    assert!(has(&live, PAGE, "b1") && has(&live, "chat", "w"));
    // A mod's own blocks (chat's widgets) each keep their note.
    ask(&mut live, "chat", "w2", "notes/B.md");
    assert!(has(&live, "chat", "w") && has(&live, "chat", "w2"));
    // The workspace's note view moves on: its page's blocks for B stop.
    live.follow("workspace", Some("notes/C.md"));
    assert!(!has(&live, PAGE, "b1"));
    ask(&mut live, PAGE, "c1", "notes/C.md");
    live.follow("workspace", Some("notes/C.md"));
    assert!(has(&live, PAGE, "c1"));
    // Its last tab closed: none left; another mod's blocks are its own.
    live.follow("workspace", None);
    assert!(!has(&live, PAGE, "c1"));
    assert!(has(&live, "chat", "w"));
}

#[test]
fn types_and_tags_page_like_every_answer() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, _seen) = started(&root);
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "create": { "path": "notes/Film.md", "text": "---\ntype: film\ntags: [cinema]\n---\nA film.\n" }, "id": "c" }),
    );
    let index = provider.vault.as_ref().unwrap().reader().unwrap();
    for kind in ["types", "tags"] {
        let all = run(index, "", &json!({ "kind": kind })).unwrap();
        let all = all["rows"].as_array().unwrap().clone();
        assert!(all.len() > 1, "{kind}: {all:?}");
        let second = run(index, "", &json!({ "kind": kind, "offset": 1, "limit": 1 })).unwrap();
        assert_eq!(second["rows"], json!([all[1]]), "{kind}");
        assert_eq!(second["offset"], 1);
    }
}

/// A task longer than the index keeps of it ticks: compared as it keeps it.
#[test]
fn a_long_task_ticks() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = started(&root);
    let long = format!("- [ ] {}\n", "long ".repeat(80));
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "create": { "path": "notes/Long.md", "text": long }, "id": "c" }),
    );
    let index = provider.vault.as_ref().unwrap().reader().unwrap();
    let rows = run(index, "", &json!({ "kind": "tasks" })).unwrap()["rows"].clone();
    let task = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["path"] == "notes/Long.md")
        .unwrap()
        .clone();
    assert!(task["text"].as_str().unwrap().len() < 400);
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "task": { "path": "notes/Long.md", "line": task["line"], "text": task["text"], "done": true }, "id": "t" }),
    );
    let ticked = last(&seen, "workspace", |msg| msg["reply"] == "t").unwrap();
    assert_eq!(ticked["ok"], true, "{ticked}");
    let text = provider
        .vault
        .as_ref()
        .unwrap()
        .read("notes/Long.md")
        .unwrap();
    assert!(text.contains("- [x] long"), "{text}");
}

/// The `live` hashes of the note view of `path`, as the workspace sees it.
fn runs(
    provider: &mut Provider,
    host: &Handle,
    seen: &super::super::tests::Seen,
    path: &str,
) -> Vec<String> {
    ask(
        provider,
        host,
        "workspace",
        json!({ "watch": { "id": "note", "kind": "note", "path": path }, "again": true }),
    );
    let note = view(seen, "workspace", "note").unwrap();
    assert_eq!(note["path"], path);
    note["live"]
        .as_array()
        .map(|hashes| {
            hashes
                .iter()
                .map(|hash| hash.as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn hash_of_block(text: &str) -> String {
    moonframe_core::source_hash(&fences(text)[0])
}

#[test]
fn the_persons_blocks_and_stock_ones_run_others_wait_for_run() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host_with(
        &root,
        json!({ "writers": ["workspace", "agent"], "editors": ["workspace"] }),
    );
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);

    // The app's own stock blocks.
    let stock = provider.vault.as_ref().unwrap().read(STOCK).unwrap();
    let all: Vec<String> = fences(&stock)
        .iter()
        .map(|source| moonframe_core::source_hash(source))
        .collect();
    assert_eq!(runs(&mut provider, &host, &seen, STOCK), all);

    // One the person wrote in the app.
    let mine = "# Mine\n\n```commonplace\nreturn mod { view = function() return ui.text(\"mine\") end }\n```\n";
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "create": { "path": "notes/Mine.md", "text": mine }, "id": "c" }),
    );
    assert_eq!(runs(&mut provider, &host, &seen, "notes/Mine.md"), [
        hash_of_block(mine)
    ]);

    // One an agent wrote, and one written outside the app (a sync, another
    // editor): neither runs until Run.
    let theirs = "# Bot\n\n```commonplace\nreturn mod { view = function() return ui.text(\"bot\") end }\n```\n";
    ask(
        &mut provider,
        &host,
        "agent",
        json!({ "create": { "path": "wiki/Bot.md", "text": theirs }, "id": "a" }),
    );
    assert!(runs(&mut provider, &host, &seen, "wiki/Bot.md").is_empty());
    let synced =
        "```commonplace\nreturn mod { view = function() return ui.text(\"synced\") end }\n```\n";
    std::fs::write(root.join("notes/Synced.md"), synced).unwrap();
    for _ in 0..50 {
        provider.tick(&host);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(runs(&mut provider, &host, &seen, "notes/Synced.md").is_empty());

    // An agent's block made of lines the person wrote in their own block of
    // the same page is not theirs.
    let page = "```commonplace\nlocal a = 1\nlocal b = 2\n```\n";
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "create": { "path": "wiki/Shared.md", "text": page }, "id": "p" }),
    );
    let mine = hash_of_block(page);
    assert_eq!(
        runs(&mut provider, &host, &seen, "wiki/Shared.md"),
        std::slice::from_ref(&mine)
    );
    let both = format!("{page}\n```commonplace\nlocal b = 2\nlocal a = 1\n```\n");
    ask(
        &mut provider,
        &host,
        "agent",
        json!({ "save": { "path": "wiki/Shared.md", "text": both, "base": page }, "id": "p2" }),
    );
    super::super::tests::after_typing(&mut provider, &host);
    let text = provider
        .vault
        .as_ref()
        .unwrap()
        .read("wiki/Shared.md")
        .unwrap();
    assert_eq!(fences(&text).len(), 2, "{text}");
    let agents = moonframe_core::source_hash(&fences(&text)[1]);
    assert!(!runs(&mut provider, &host, &seen, "wiki/Shared.md").contains(&agents));

    // A person's line added inside the agent's block does not make it theirs.
    let edited = theirs.replace("return mod", "-- checked\nreturn mod");
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "save": { "path": "wiki/Bot.md", "text": edited, "base": theirs }, "id": "e" }),
    );
    super::super::tests::after_typing(&mut provider, &host);
    let text = provider
        .vault
        .as_ref()
        .unwrap()
        .read("wiki/Bot.md")
        .unwrap();
    assert!(text.contains("-- checked"), "{text}");
    assert!(runs(&mut provider, &host, &seen, "wiki/Bot.md").is_empty());

    // Run, from a component the person's editor drew, is kept by hash;
    // from anyone else it is refused.
    let bot = hash_of_block(&text);
    ask(
        &mut provider,
        &host,
        "agent",
        json!({ "live_approve": bot }),
    );
    assert!(runs(&mut provider, &host, &seen, "wiki/Bot.md").is_empty());
    ask(&mut provider, &host, PAGE, json!({ "live_approve": bot }));
    assert_eq!(
        runs(&mut provider, &host, &seen, "wiki/Bot.md"),
        std::slice::from_ref(&bot)
    );
    // Kept in the cache folder, outside the vault, for the next launch.
    let kept = Trust::open(&root.with_extension("index.sqlite"));
    let mut fresh = kept;
    assert_eq!(fresh.runs(None, "wiki/Bot.md", &text), [bot]);
    assert!(
        !std::fs::read_to_string(root.join("wiki/Bot.md"))
            .unwrap()
            .contains("approved")
    );
}

/// A block the person wrote, cut or reordered by someone else, is new code:
/// it waits for Run though every line of it is theirs; and text history has
/// not taken in yet is not judged at all.
#[test]
fn a_persons_block_changed_by_another_waits_for_run() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host_with(
        &root,
        json!({ "writers": ["workspace", "agent"], "editors": ["workspace"] }),
    );
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    let page = "# Guarded\n\n```commonplace\nif not confirmed then return end\nwipe()\n```\n";
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "create": { "path": "notes/Guarded.md", "text": page }, "id": "g" }),
    );
    let mine = hash_of_block(page);
    assert_eq!(
        runs(&mut provider, &host, &seen, "notes/Guarded.md"),
        std::slice::from_ref(&mine)
    );

    // On disk but not yet in history: nothing is judged, nothing kept.
    let vault = provider.vault.as_ref().unwrap();
    let saved = vault.read("notes/Guarded.md").unwrap();
    let extra = format!("{saved}\nA line.\n");
    // Typed by the person, as their editor's create recorded it.
    let mut trust = Trust::default();
    trust.typed(&saved, "").unwrap();
    assert!(
        trust
            .runs(vault.history(), "notes/Guarded.md", &extra)
            .is_empty()
    );
    assert_eq!(trust.runs(vault.history(), "notes/Guarded.md", &saved), [
        mine
    ]);

    // An outside editor cuts the guard: what is left was never written.
    let cut = saved.replace("if not confirmed then return end\n", "");
    std::fs::write(root.join("notes/Guarded.md"), &cut).unwrap();
    for _ in 0..50 {
        provider.tick(&host);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let text = provider
        .vault
        .as_ref()
        .unwrap()
        .read("notes/Guarded.md")
        .unwrap();
    assert_eq!(text, cut);
    // Not taken in yet: not judged.
    assert!(runs(&mut provider, &host, &seen, "notes/Guarded.md").is_empty());
    // Taken in, as made elsewhere: every line left is the person's, but
    // the block is not one they wrote.
    let vault = provider.vault.as_ref().unwrap();
    // Nothing is left to take in where the ticks above took so long that the
    // provider did it.
    vault.absorb_external().unwrap();
    let history = vault.history().unwrap();
    let head = history.head_oid().unwrap().unwrap();
    assert_eq!(
        history.read(&head, "notes/Guarded.md").unwrap().unwrap(),
        cut
    );
    assert!(
        Trust::default()
            .runs(Some(history), "notes/Guarded.md", &cut)
            .is_empty()
    );
    assert!(runs(&mut provider, &host, &seen, "notes/Guarded.md").is_empty());

    // The person saving beside the cut block, in their editor, leaves it
    // as it was: their save did not add it.
    let beside = cut.replace("# Guarded", "# Guarded, still");
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "save": { "path": "notes/Guarded.md", "text": beside, "base": cut }, "id": "s0" }),
    );
    super::super::tests::after_typing(&mut provider, &host);
    assert!(runs(&mut provider, &host, &seen, "notes/Guarded.md").is_empty());
    let cut = beside;

    // The person cutting it themselves is their code.
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "save": { "path": "notes/Guarded.md", "text": saved, "base": cut }, "id": "s1" }),
    );
    super::super::tests::after_typing(&mut provider, &host);
    let short = saved.replace("wipe()\n", "");
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "save": { "path": "notes/Guarded.md", "text": short, "base": saved }, "id": "s2" }),
    );
    super::super::tests::after_typing(&mut provider, &host);
    assert_eq!(runs(&mut provider, &host, &seen, "notes/Guarded.md"), [
        hash_of_block(&short)
    ]);
}

/// What reaches the person's commit without their having written it, an
/// outside edit merged into their save or an old version they restore,
/// does not run.
#[test]
fn a_block_merged_into_or_restored_by_a_persons_save_waits_for_run() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host_with(
        &root,
        json!({ "writers": ["workspace", "agent"], "editors": ["workspace"] }),
    );
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    let read =
        |provider: &Provider, path: &str| provider.vault.as_ref().unwrap().read(path).unwrap();

    // An outside editor adds a block; the person saves an unrelated line
    // before the sweep takes the edit in, and the save merges it.
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "create": { "path": "notes/Plain.md", "text": "# Plain\n\nA line.\n\nB line.\n\nC line.\n" }, "id": "c" }),
    );
    let mine = read(&provider, "notes/Plain.md");
    let block =
        "\n```commonplace\nreturn mod { view = function() return ui.text(\"in\") end }\n```\n";
    std::fs::write(root.join("notes/Plain.md"), format!("{mine}{block}")).unwrap();
    let typed = mine.replace("A line.", "Another.");
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "save": { "path": "notes/Plain.md", "text": typed, "base": mine }, "id": "s" }),
    );
    super::super::tests::after_typing(&mut provider, &host);
    let text = read(&provider, "notes/Plain.md");
    assert!(
        text.contains("Another.") && text.contains("ui.text(\"in\")"),
        "{text}"
    );
    assert!(runs(&mut provider, &host, &seen, "notes/Plain.md").is_empty());

    // An agent's block the person removed, then brought back by restoring
    // the agent's version.
    let theirs = "# Bot\n\n```commonplace\nreturn mod { view = function() return ui.text(\"bot\") end }\n```\n";
    ask(
        &mut provider,
        &host,
        "agent",
        json!({ "create": { "path": "wiki/Bot.md", "text": theirs }, "id": "a" }),
    );
    let agents = {
        let history = provider.vault.as_ref().unwrap().history().unwrap();
        history.head_oid().unwrap().unwrap()
    };
    let before = read(&provider, "wiki/Bot.md");
    let cut = before.replace(
        "```commonplace\nreturn mod { view = function() return ui.text(\"bot\") end }\n```\n",
        "",
    );
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "save": { "path": "wiki/Bot.md", "text": cut, "base": before }, "id": "e" }),
    );
    super::super::tests::after_typing(&mut provider, &host);
    assert!(!read(&provider, "wiki/Bot.md").contains("commonplace"));
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "restore": { "path": "wiki/Bot.md", "oid": agents }, "id": "r" }),
    );
    let text = read(&provider, "wiki/Bot.md");
    assert!(text.contains("commonplace"), "{text}");
    assert!(runs(&mut provider, &host, &seen, "wiki/Bot.md").is_empty());
}

/// A conflict copy saved beside a note holds text the person did not write
/// there: an outside edit's block in either side waits for Run.
#[test]
fn a_block_in_a_conflict_copy_waits_for_run() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host_with(
        &root,
        json!({ "writers": ["workspace"], "editors": ["workspace"] }),
    );
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "create": { "path": "notes/Plain.md", "text": "# Plain\n\nA line.\n" }, "id": "c" }),
    );
    let vault = provider.vault.as_ref().unwrap();
    let mine = vault.read("notes/Plain.md").unwrap();
    let block = "```commonplace\nreturn mod { view = function() return ui.text(\"in\") end }\n```";
    std::fs::write(root.join("notes/Plain.md"), mine.replace("A line.", block)).unwrap();
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "save": { "path": "notes/Plain.md", "text": mine.replace("A line.", "Another."), "base": mine }, "id": "s" }),
    );
    super::super::tests::after_typing(&mut provider, &host);
    let saved = last(&seen, "workspace", |msg| msg["reply"] == "s").unwrap();
    assert_eq!(saved["outcome"], "conflict", "{saved}");
    let copy = saved["copy"].as_str().unwrap().to_string();
    let mut seen_block = false;
    for path in ["notes/Plain.md", copy.as_str()] {
        let text = provider.vault.as_ref().unwrap().read(path).unwrap();
        if text.contains("ui.text(\"in\")") {
            seen_block = true;
            assert!(runs(&mut provider, &host, &seen, path).is_empty(), "{path}");
        }
    }
    assert!(seen_block);
}

/// The person editing beside an agent's block, in their own editor, does
/// not make the block theirs: only what their save adds is.
#[test]
fn editing_beside_an_agents_block_leaves_it_waiting() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host_with(
        &root,
        json!({ "writers": ["workspace", "agent"], "editors": ["workspace"] }),
    );
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    let theirs = "# Bot\n\nIntro.\n\n```commonplace\nreturn mod { view = function() return ui.text(\"bot\") end }\n```\n";
    ask(
        &mut provider,
        &host,
        "agent",
        json!({ "create": { "path": "wiki/Bot.md", "text": theirs }, "id": "a" }),
    );
    let before = provider
        .vault
        .as_ref()
        .unwrap()
        .read("wiki/Bot.md")
        .unwrap();
    let edited = before.replace("Intro.", "Intro, read.");
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "save": { "path": "wiki/Bot.md", "text": edited, "base": before }, "id": "e" }),
    );
    super::super::tests::after_typing(&mut provider, &host);
    let text = provider
        .vault
        .as_ref()
        .unwrap()
        .read("wiki/Bot.md")
        .unwrap();
    assert!(text.contains("Intro, read."), "{text}");
    assert!(runs(&mut provider, &host, &seen, "wiki/Bot.md").is_empty());
}

/// A person's block whose lines an outside edit only reorders is another
/// program, though history still gives every line to the person.
#[test]
fn a_persons_block_reordered_elsewhere_waits_for_run() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host_with(
        &root,
        json!({ "writers": ["workspace"], "editors": ["workspace"] }),
    );
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    let page =
        "# Order\n\n```commonplace\nlocal ok = check()\nif ok then return end\nwipe()\n```\n";
    ask(
        &mut provider,
        &host,
        "workspace",
        json!({ "create": { "path": "notes/Order.md", "text": page }, "id": "c" }),
    );
    let saved = provider
        .vault
        .as_ref()
        .unwrap()
        .read("notes/Order.md")
        .unwrap();
    assert_eq!(runs(&mut provider, &host, &seen, "notes/Order.md"), [
        hash_of_block(&saved)
    ]);
    let swapped = saved.replace(
        "if ok then return end\nwipe()\n",
        "wipe()\nif ok then return end\n",
    );
    std::fs::write(root.join("notes/Order.md"), &swapped).unwrap();
    provider
        .vault
        .as_ref()
        .unwrap()
        .absorb_external()
        .unwrap()
        .unwrap();
    assert!(runs(&mut provider, &host, &seen, "notes/Order.md").is_empty());
}
