//! The provider driven as the app drives it: started on a vault, mods
//! watching views, saving, capturing, and the file changed elsewhere.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::*,
    moonframe_providers::{Event, from_json},
    std::{fs, path::Path, sync::Mutex, thread, time::Duration},
};

pub(super) type Seen = Arc<Mutex<Vec<(String, Value)>>>;

fn host(vault: &Path) -> (Handle, Seen) {
    host_with(
        vault,
        json!({ "writers": ["library", "workspace"], "editors": ["library", "workspace"] }),
    )
}

/// A host whose settings add `extra` (such as `writers`) to the vault's.
pub(super) fn host_with(vault: &Path, extra: Value) -> (Handle, Seen) {
    let seen: Seen = Arc::default();
    let sink = Arc::clone(&seen);
    let events: moonframe_providers::Events = Arc::new(move |event| match event {
        Event::Sent { to, msg, .. } => sink.lock().unwrap().push((to, to_json(&msg))),
        Event::Published { data, .. } => sink
            .lock()
            .unwrap()
            .push(("app".to_string(), to_json(&data))),
        _ => {},
    });
    let mut settings = json!({
        "vault": vault.display().to_string(),
        "index": vault.with_extension("index.sqlite").display().to_string(),
    });
    if let (Some(settings), Some(extra)) = (settings.as_object_mut(), extra.as_object()) {
        settings.extend(extra.clone());
    }
    let settings = from_json(&settings).unwrap();
    let folder = vault.with_extension("provider");
    fs::create_dir_all(&folder).unwrap();
    (Handle::new("notes", &folder, settings, events), seen)
}

pub(super) fn ask(provider: &mut Provider, host: &Handle, from: &str, message: Value) {
    provider.receive(host, from, from_json(&message).unwrap());
}

/// The newest message sent to `to` that `pick` accepts.
pub(super) fn last(seen: &Seen, to: &str, pick: impl Fn(&Value) -> bool) -> Option<Value> {
    seen.lock()
        .unwrap()
        .iter()
        .rev()
        .find(|(who, msg)| who == to && pick(msg))
        .map(|(_, msg)| msg.clone())
}

pub(super) fn view(seen: &Seen, to: &str, id: &str) -> Option<Value> {
    last(seen, to, |msg| msg["view"] == id).map(|msg| msg["data"].clone())
}

/// Ticks the provider until its asynchronous initial background scan finishes.
pub(super) fn wait_ready(provider: &mut Provider, host: &Handle, seen: &Seen) {
    // Long, for a machine busy with other builds: it only waits as needed.
    let deadline = Instant::now() + Duration::from_secs(30);
    while Instant::now() < deadline {
        provider.tick(host);
        if last(seen, "app", |msg| msg["status"] == "ready").is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("provider never became ready");
}

#[test]
fn views_follow_saves_captures_and_edits_made_elsewhere() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host(&root);
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    let summary = last(&seen, "app", |_| true).unwrap();
    assert_eq!(summary["available"], true);
    assert_eq!(summary["status"], "ready");

    // A list of notes, and one note's text.
    ask(
        &mut provider,
        &host,
        "library",
        json!({ "watch": { "id": "list", "kind": "list", "folder": "notes" } }),
    );
    let list = view(&seen, "library", "list").unwrap();
    assert!(
        list["rows"]
            .as_array()
            .unwrap()
            .iter()
            .any(|row| row["title"] == "Welcome"),
        "{list}"
    );
    ask(
        &mut provider,
        &host,
        "library",
        json!({ "watch": { "id": "open", "kind": "note", "path": "notes/Welcome.md" } }),
    );
    let note = view(&seen, "library", "open").unwrap();
    let base = note["text"].as_str().unwrap().to_string();

    // Typing: written once it stops, and not sent back to the editor.
    let edited = format!("{base}\nA new line, see [[Inbox ideas]].\n");
    ask(
        &mut provider,
        &host,
        "library",
        json!({ "save": { "path": "notes/Welcome.md", "text": edited, "base": base }, "id": "s1" }),
    );
    provider.tick(&host);
    assert!(
        last(&seen, "library", |msg| msg["action"] == "save").is_none(),
        "written before typing stopped"
    );
    thread::sleep(QUIET + Duration::from_millis(50));
    provider.tick(&host);
    let saved = last(&seen, "library", |msg| msg["action"] == "save").unwrap();
    assert_eq!(
        (
            saved["ok"].clone(),
            saved["outcome"].clone(),
            saved["reply"].clone()
        ),
        (json!(true), json!("written"), json!("s1"))
    );
    assert_eq!(
        fs::read_to_string(root.join("notes/Welcome.md")).unwrap(),
        edited
    );
    let echoed = view(&seen, "library", "open").unwrap();
    assert!(
        echoed.get("text").is_none() && echoed["own"] == true,
        "{echoed}"
    );

    // Captured into the inbox, by a writer only.
    ask(
        &mut provider,
        &host,
        "library",
        json!({ "capture": { "text": "an idea" }, "id": "c1" }),
    );
    assert_eq!(
        last(&seen, "library", |msg| msg["reply"] == "c1").unwrap()["ok"],
        true
    );
    assert!(
        fs::read_to_string(root.join("inbox.md"))
            .unwrap()
            .starts_with("- an idea\n")
    );
    ask(
        &mut provider,
        &host,
        "stranger",
        json!({ "capture": { "text": "nope" }, "id": "c2" }),
    );
    assert_eq!(
        last(&seen, "stranger", |msg| msg["reply"] == "c2").unwrap()["ok"],
        false
    );

    // Changed in another editor: the view and indexed list both get the new text.
    fs::write(root.join("notes/Welcome.md"), "Rewritten in Obsidian.\n").unwrap();
    let mut fresh = None;
    let mut fresh_list = None;
    for _ in 0..40 {
        thread::sleep(Duration::from_millis(100));
        provider.tick(&host);
        fresh = view(&seen, "library", "open")
            .filter(|data| data["text"] == "Rewritten in Obsidian.\n");
        fresh_list = view(&seen, "library", "list").filter(|list| {
            list["rows"][0]["excerpt"]
                .as_str()
                .is_some_and(|excerpt| excerpt.starts_with("Rewritten"))
        });
        if fresh.is_some() && fresh_list.is_some() {
            break;
        }
    }
    assert!(fresh.is_some(), "the watcher never saw the edit");
    let list = view(&seen, "library", "list").unwrap();
    assert!(
        fresh_list.is_some(),
        "the list index never reflected the edit: {list}"
    );
}

#[test]
fn a_missing_vault_is_made_with_the_starting_layout() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("New vault");
    let (host, seen) = host(&root);
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    assert!(root.join("AGENTS.md").is_file() && root.join("journal").is_dir());
    let summary = last(&seen, "app", |_| true).unwrap();
    // Welcome, the stock live blocks and the books they show: every one
    // made, and counted as the notes folder holds them.
    for (path, _) in live::STARTER {
        assert!(root.join(path).is_file(), "{path}");
    }
    let made = fs::read_dir(root.join("notes")).unwrap().count();
    assert!(made > live::STARTER.len());
    assert_eq!(summary["counts"]["notes"], made);
    assert_eq!(summary["vault"]["name"], "New vault");
}

/// A provider started on a new vault, past its first scan.
pub(super) fn started(root: &Path) -> (Provider, Handle, Seen) {
    let (host, seen) = host(root);
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    (provider, host, seen)
}

/// Ticks until edits waiting for typing to stop are due, and once more.
pub(super) fn after_typing(provider: &mut Provider, host: &Handle) {
    thread::sleep(QUIET + Duration::from_millis(50));
    provider.tick(host);
}

fn save(
    provider: &mut Provider,
    host: &Handle,
    from: &str,
    path: &str,
    text: &str,
    base: Option<&str>,
) {
    let mut save = json!({ "path": path, "text": text });
    if let Some(base) = base {
        save["base"] = json!(base);
    }
    ask(provider, host, from, json!({ "save": save, "id": "save" }));
}

#[test]
fn edits_still_waiting_are_written_when_the_provider_stops() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, _) = started(&root);
    save(
        &mut provider,
        &host,
        "library",
        "notes/Welcome.md",
        "Typed just before quitting.\n",
        None,
    );
    // The app quits within the half second typing is given to stop.
    drop(provider);
    assert_eq!(
        fs::read_to_string(root.join("notes/Welcome.md")).unwrap(),
        "Typed just before quitting.\n"
    );
}

#[test]
fn a_save_is_news_to_every_editor_but_the_one_that_made_it() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = started(&root);
    let path = "notes/Welcome.md";
    fs::write(root.join(path), "one\n\ntwo\n\nthree\n").unwrap();
    provider.vault.as_ref().unwrap().refresh_high(path).unwrap();
    for layout in ["library", "workspace"] {
        ask(
            &mut provider,
            &host,
            layout,
            json!({ "watch": { "id": "note", "kind": "note", "path": path } }),
        );
    }
    let old = view(&seen, "workspace", "note").unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string();

    // Library changes the first block.
    save(
        &mut provider,
        &host,
        "library",
        path,
        "ONE\n\ntwo\n\nthree\n",
        Some(&old),
    );
    after_typing(&mut provider, &host);
    let library = view(&seen, "library", "note").unwrap();
    assert!(
        library.get("text").is_none() && library["own"] == true,
        "{library}"
    );
    let workspace = view(&seen, "workspace", "note").unwrap();
    assert_eq!(workspace["text"], "ONE\n\ntwo\n\nthree\n", "{workspace}");

    // Workspace, still on its old copy, changes the last block: Library's
    // change stays, merged from the text Workspace started from.
    save(
        &mut provider,
        &host,
        "workspace",
        path,
        "one\n\ntwo\n\nTHREE\n",
        Some(&old),
    );
    after_typing(&mut provider, &host);
    assert_eq!(
        fs::read_to_string(root.join(path)).unwrap(),
        "ONE\n\ntwo\n\nTHREE\n"
    );
    let answer = last(&seen, "workspace", |msg| msg["action"] == "save").unwrap();
    assert_eq!(answer["outcome"], "merged", "{answer}");

    // Library is given the merged text in turn.
    let library = view(&seen, "library", "note").unwrap();
    assert_eq!(library["text"], "ONE\n\ntwo\n\nTHREE\n", "{library}");
}

#[test]
fn a_failed_save_is_answered_kept_and_tried_again() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = started(&root);
    // A folder where the note should be: the write fails.
    let path = "notes/Blocked.md";
    fs::create_dir_all(root.join(path)).unwrap();
    save(
        &mut provider,
        &host,
        "library",
        path,
        "Words worth keeping.\n",
        None,
    );
    after_typing(&mut provider, &host);
    let failed = last(&seen, "library", |msg| msg["action"] == "save").unwrap();
    assert_eq!(
        (
            failed["ok"].clone(),
            failed["kept"].clone(),
            failed["path"].clone()
        ),
        (json!(false), json!(true), json!(path)),
        "{failed}"
    );
    assert!(failed["error"].is_string());

    // Not tried again before its wait is over.
    provider.tick(&host);
    let count = |seen: &Seen| {
        seen.lock()
            .unwrap()
            .iter()
            .filter(|(to, msg)| to == "library" && msg["action"] == "save")
            .count()
    };
    assert_eq!(count(&seen), 1);

    // The way is clear again: the next try writes it.
    fs::remove_dir(root.join(path)).unwrap();
    thread::sleep(save::retry_delay(1) + Duration::from_millis(50));
    provider.tick(&host);
    let saved = last(&seen, "library", |msg| msg["action"] == "save").unwrap();
    assert_eq!(saved["ok"], true, "{saved}");
    assert_eq!(
        fs::read_to_string(root.join(path)).unwrap(),
        "Words worth keeping.\n"
    );
}

#[test]
fn a_note_with_an_unwritten_edit_is_not_moved_away() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, seen) = started(&root);
    let path = "notes/Blocked.md";
    fs::create_dir_all(root.join(path)).unwrap();
    save(&mut provider, &host, "library", path, "Kept.\n", None);
    after_typing(&mut provider, &host);
    // The retry would bring the note back at its old place.
    for action in [
        json!({ "trash": path }),
        json!({ "rename": { "from": path, "to": "notes/Elsewhere" } }),
    ] {
        ask(&mut provider, &host, "library", action);
        let refused = last(&seen, "library", |msg| {
            msg["ok"] == false && msg["action"].is_null()
        })
        .unwrap();
        assert!(
            refused["error"].as_str().unwrap().contains("not saved yet"),
            "{refused}"
        );
    }
    assert!(provider.unsaved(path));
}

#[test]
fn todays_views_move_on_at_midnight() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host(&root);
    let mut provider = Provider::default();
    provider.clock = Some("2026-11-10".to_string());
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    ask(
        &mut provider,
        &host,
        "journal",
        json!({ "watch": { "id": "days", "kind": "journal", "days": 2 } }),
    );
    let days = view(&seen, "journal", "days").unwrap();
    assert_eq!(days["rows"][0]["date"], "2026-11-10");
    assert_eq!(days["rows"][0]["today"], true);

    // Left open overnight, with nothing else changing.
    provider.clock = Some("2026-11-11".to_string());
    provider.tick(&host);
    let days = view(&seen, "journal", "days").unwrap();
    assert_eq!(days["rows"][0]["date"], "2026-11-11", "{days}");
    let summary = last(&seen, "app", |_| true).unwrap();
    assert_eq!(summary["today"], "2026-11-11");
}

#[test]
fn a_mod_cannot_watch_unbounded_history_views() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host(&root);
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    let refused = |data: Option<Value>| {
        data.and_then(|data| data["error"].as_str().map(str::to_string))
            .is_some_and(|error| error.starts_with("too many"))
    };
    let watch = |provider: &mut Provider, from: &str, id: &str| {
        ask(
            provider,
            &host,
            from,
            json!({ "watch": { "id": id, "kind": "history", "path": "notes/Welcome.md" } }),
        );
    };

    for n in 0..8 {
        watch(&mut provider, "spammer", &format!("h{n}"));
        assert!(!refused(view(&seen, "spammer", &format!("h{n}"))));
    }
    watch(&mut provider, "spammer", "h8");
    assert!(refused(view(&seen, "spammer", "h8")));
    assert_eq!(provider.views.len(), 8);

    // Asking again under an id it already has replaces, not adds.
    ask(
        &mut provider,
        &host,
        "spammer",
        json!({ "watch": { "id": "h0", "kind": "history", "path": "notes/Inbox ideas.md" } }),
    );
    assert!(!refused(view(&seen, "spammer", "h0")));

    // Another mod has its own allowance, and other kinds still fit.
    watch(&mut provider, "library", "h0");
    assert!(!refused(view(&seen, "library", "h0")));
    ask(
        &mut provider,
        &host,
        "spammer",
        json!({ "watch": { "id": "list", "kind": "list", "folder": "notes" } }),
    );
    assert!(!refused(view(&seen, "spammer", "list")));
    assert_eq!(provider.views.len(), 10);
}

#[cfg(feature = "history")]
#[test]
fn an_agent_mod_cannot_rewrite_what_a_person_wrote() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host_with(
        &root,
        json!({ "writers": ["library", "agent"], "editors": ["library"] }),
    );
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    let answer = |provider: &mut Provider, from: &str, id: &str, message: Value| {
        let mut message = message;
        message["id"] = json!(id);
        ask(provider, &host, from, message);
        last(&seen, from, |msg| msg["reply"] == id).unwrap()
    };

    let mine = "---\nstatus: draft\n---\n\nMy own words. ^m1\n";
    let made = answer(
        &mut provider,
        "library",
        "a",
        json!({ "create": { "path": "notes/Mine.md", "text": mine } }),
    );
    assert_eq!(made["ok"], true, "{made}");

    // The agent may neither change nor delete what the person wrote.
    for (id, message) in [
        (
            "b",
            json!({ "set_prop": { "path": "notes/Mine.md", "key": "status", "value": "done" } }),
        ),
        ("c", json!({ "trash": "notes/Mine.md" })),
    ] {
        let refused = answer(&mut provider, "agent", id, message);
        assert_eq!(refused["ok"], false, "{refused}");
    }
    assert!(
        provider
            .vault
            .as_ref()
            .unwrap()
            .read("notes/Mine.md")
            .unwrap()
            .contains("status: draft")
    );
    let moved = answer(
        &mut provider,
        "agent",
        "c2",
        json!({ "rename": { "from": "notes/Mine.md", "to": "notes/Taken.md" } }),
    );
    assert_eq!(moved["ok"], false, "{moved}");

    // Its own note it may change, and its changes are recorded as its own.
    let own = answer(
        &mut provider,
        "agent",
        "d",
        json!({ "create": { "path": "wiki/Bot.md", "text": "---\nstatus: draft\n---\n\nSynthesis. ^b1\n" } }),
    );
    assert_eq!(own["ok"], true, "{own}");
    let edited = answer(
        &mut provider,
        "agent",
        "e",
        json!({ "set_prop": { "path": "wiki/Bot.md", "key": "status", "value": "done" } }),
    );
    assert_eq!(edited["ok"], true, "{edited}");
    let history = provider.vault.as_ref().unwrap().history().unwrap();
    let log = history.log_path("wiki/Bot.md", 5, None).unwrap();
    assert!(
        log.iter()
            .all(|entry| entry.actor == Some(crate::Actor::Assistant)),
        "{log:?}"
    );

    // The person may still change their own note.
    let theirs = answer(
        &mut provider,
        "library",
        "f",
        json!({ "set_prop": { "path": "notes/Mine.md", "key": "status", "value": "done" } }),
    );
    assert_eq!(theirs["ok"], true, "{theirs}");

    // Renaming a section other notes link to would rewrite their text; a
    // note history does not hold as it is cannot be judged: both refused.
    answer(
        &mut provider,
        "agent",
        "h1",
        json!({ "create": { "path": "wiki/Linked.md", "text": "## Old\n\nText.\n" } }),
    );
    answer(
        &mut provider,
        "library",
        "h2",
        json!({ "create": { "path": "notes/Links.md", "text": "See [[Linked#Old]].\n" } }),
    );
    let root = provider.vault.as_ref().unwrap().root().to_path_buf();
    fs::write(root.join(".gitignore"), "private/\n").unwrap();
    fs::create_dir_all(root.join("private")).unwrap();
    fs::write(root.join("private/secret.md"), "## Plan\n\nMine.\n").unwrap();
    answer(
        &mut provider,
        "agent",
        "h2b",
        json!({ "create": { "path": "wiki/Self.md", "text": "## Idea\n\nSee [[#Idea]].\n" } }),
    );
    for (id, path, from) in [
        ("h3", "wiki/Linked.md", "Old"),
        ("h4", "private/secret.md", "Plan"),
        ("h4b", "wiki/Self.md", "Idea"),
    ] {
        let refused = answer(
            &mut provider,
            "agent",
            id,
            json!({ "rename_section": { "path": path, "from": from, "to": "New" } }),
        );
        assert_eq!(refused["ok"], false, "{refused}");
    }
    answer(
        &mut provider,
        "agent",
        "h4c",
        json!({ "create": { "path": "wiki/Other.md", "text": "## Ideas\n\nSee [[Linked#Ideas]] and `[[#Ideas]]`.\n" } }),
    );
    let renamed = answer(
        &mut provider,
        "agent",
        "h4d",
        json!({ "rename_section": { "path": "wiki/Other.md", "from": "Ideas", "to": "Plans" } }),
    );
    assert_eq!(renamed["ok"], true, "{renamed}");
    assert!(vault_text_of(&provider, "notes/Links.md").contains("[[Linked#Old]]"));

    // Old versions may hold what a person removed: agents may not restore them.
    let oid = provider
        .vault
        .as_ref()
        .unwrap()
        .history()
        .unwrap()
        .head_oid()
        .unwrap()
        .unwrap();
    let restored = answer(
        &mut provider,
        "agent",
        "h5",
        json!({ "restore": { "path": "wiki/Bot.md", "oid": oid } }),
    );
    assert_eq!(restored["ok"], false, "{restored}");
    let moved = answer(
        &mut provider,
        "agent",
        "h6",
        json!({ "open_vault": "/tmp" }),
    );
    assert_eq!(moved["ok"], false, "{moved}");

    // A save rewriting the person's prose (no `^anchor` on it) is refused
    // once, and not kept to be tried forever.
    let vault_text =
        |provider: &Provider, path: &str| provider.vault.as_ref().unwrap().read(path).unwrap();
    let current = vault_text(&provider, "notes/Mine.md");
    let rewritten = current.replace("My own words.", "Other words.");
    save(
        &mut provider,
        &host,
        "agent",
        "notes/Mine.md",
        &rewritten,
        Some(&current),
    );
    thread::sleep(QUIET + Duration::from_millis(50));
    provider.tick(&host);
    let refused = last(&seen, "agent", |msg| msg["action"] == "save").unwrap();
    assert_eq!(
        (refused["ok"].clone(), refused["kept"].clone()),
        (json!(false), json!(false)),
        "{refused}"
    );
    assert!(provider.pending.is_empty());
    assert!(vault_text(&provider, "notes/Mine.md").contains("My own words."));

    // An agent's edit of its own text from an older base merges with the
    // person's edit made meanwhile, and passes.
    let mixed = "## Person\n\nTheirs.\n\n## Agent\n\nDraft.\n";
    answer(
        &mut provider,
        "agent",
        "g",
        json!({ "create": { "path": "wiki/Mixed.md", "text": mixed } }),
    );
    let base = vault_text(&provider, "wiki/Mixed.md");
    let person = base.replace("Theirs.", "Theirs, edited.");
    save(
        &mut provider,
        &host,
        "library",
        "wiki/Mixed.md",
        &person,
        Some(&base),
    );
    thread::sleep(QUIET + Duration::from_millis(50));
    provider.tick(&host);
    let agent = base.replace("Draft.", "Final.");
    save(
        &mut provider,
        &host,
        "agent",
        "wiki/Mixed.md",
        &agent,
        Some(&base),
    );
    thread::sleep(QUIET + Duration::from_millis(50));
    provider.tick(&host);
    let merged = last(&seen, "agent", |msg| {
        msg["action"] == "save" && msg["path"] == "wiki/Mixed.md"
    })
    .unwrap();
    assert_eq!(merged["ok"], true, "{merged}");
    let text = vault_text(&provider, "wiki/Mixed.md");
    assert!(
        text.contains("Theirs, edited.") && text.contains("Final."),
        "{text}"
    );
}

#[cfg(feature = "history")]
fn vault_text_of(provider: &Provider, path: &str) -> String {
    provider.vault.as_ref().unwrap().read(path).unwrap()
}

#[test]
fn only_a_persons_editors_may_watch_diffs() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (host, seen) = host(&root);
    let mut provider = Provider::default();
    provider.start(&host).unwrap();
    wait_ready(&mut provider, &host, &seen);
    let diff =
        json!({ "watch": { "id": "d", "kind": "diff", "path": "notes/Welcome.md", "from": "" } });
    ask(&mut provider, &host, "stranger", diff.clone());
    let refused = view(&seen, "stranger", "d").unwrap();
    assert!(
        refused["error"].as_str().unwrap().contains("editors"),
        "{refused}"
    );
    assert!(provider.views.is_empty());
    ask(&mut provider, &host, "library", diff);
    assert_eq!(provider.views.len(), 1);
}

#[cfg(feature = "history")]
#[test]
fn an_import_is_committed_as_the_imports_not_the_persons() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    let (mut provider, host, _seen) = started(&root);
    let vault_root = provider.vault.as_ref().unwrap().root().to_path_buf();
    let imported = "# Imported\n\nFrom Notes.app.\n";
    fs::write(vault_root.join("notes/Imported.md"), imported).unwrap();
    // Imported, then edited by the person before the import ended.
    fs::write(
        vault_root.join("notes/Edited.md"),
        "# Edited\n\nTheirs now.\n",
    )
    .unwrap();
    if let Ok(mut state) = provider.import.lock() {
        *state = ImportState {
            running: true,
            owner: "agent".to_string(),
            vault: Some(vault_root.clone()),
            ..ImportState::default()
        };
    }
    // Mid-import, the external sweep leaves the new note alone.
    provider.external_dirty = Some(Instant::now() - Duration::from_secs(600));
    provider.tick(&host);
    let history = provider.vault.as_ref().unwrap().history().unwrap();
    assert!(
        history
            .log_path("notes/Imported.md", 5, None)
            .unwrap()
            .is_empty()
    );

    if let Ok(mut state) = provider.import.lock() {
        state.running = false;
        state.finished = true;
        state.written = vec![
            (
                "notes/Imported.md".to_string(),
                crate::text::digest(imported),
            ),
            (
                "notes/Edited.md".to_string(),
                crate::text::digest("# Edited\n"),
            ),
        ];
    }
    provider.tick(&host);
    assert!(provider.journal_dirty.is_some());
    let history = provider.vault.as_ref().unwrap().history().unwrap();
    let log = history.log_path("notes/Imported.md", 5, None).unwrap();
    assert!(!log.is_empty());
    assert!(
        log.iter()
            .all(|entry| entry.actor == Some(crate::Actor::Import)),
        "{log:?}"
    );
    let edited = history.log_path("notes/Edited.md", 5, None).unwrap();
    assert!(
        edited
            .iter()
            .all(|entry| entry.actor != Some(crate::Actor::Import)),
        "{edited:?}"
    );
}
