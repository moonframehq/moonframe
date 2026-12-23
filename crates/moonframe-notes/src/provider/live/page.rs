//! Live blocks end to end, without a window: Commonplace's real note-page
//! component, drawn by a mod in a Moonframe workspace, running the stock
//! blocks on the `ui.luau` worker, their queries and writes passed to this
//! provider and its answers back, as the app passes them. A test that it all
//! joins up, and the timing the PR's numbers come from.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    super::{
        super::tests::{Seen, host_with, wait_ready},
        Live,
    },
    crate::provider::Provider,
    moonframe_core::{LuauMount, Node, Workspace, luau_mount::Shown},
    moonframe_providers::{Handle, Native as _, from_json},
    serde_json::{Value, json},
    std::{
        fs,
        path::Path,
        time::{Duration, Instant},
    },
};

const STOCK: &str = "notes/Live blocks.md";
/// The note-page instance the mod draws: where the blocks ask from.
const PAGE: &str = "workspace/note-page#w";

const SHELL: &str = r#"return mod { view = function() return ui.mount "workspace" end }"#;

/// A mod drawing the open note with note-page, relaying what its blocks
/// write, as Commonplace's workspace mod does.
const HOST: &str = r#"
local note_page = use "note-page"
return mod {
  init = function() return { note = nil } end,
  update = function(state, msg)
    if type(msg) ~= "table" then return end
    if msg.view == "note" then
      state.note = msg.data
    elseif msg.watch then
      return state, { { to = "provider:notes", msg = { watch = msg.watch } } }
    elseif type(msg.live_write) == "table" then
      local write = table.clone(msg.live_write)
      write.id = "live-write"
      return state, { { to = "provider:notes", msg = write } }
    end
  end,
  view = function(state)
    if not state.note then return ui.text "opening" end
    return note_page { id = "w", note = state.note, live = true }
  end,
}
"#;

pub(super) struct Rig {
    pub workspace: Workspace,
    pub provider: Provider,
    host: Handle,
    seen: Seen,
    _app: tempfile::TempDir,
}

impl Rig {
    /// A vault at `root` (made with the starter layout when new), and the
    /// workspace showing its stock live blocks.
    pub(super) fn open(root: &Path) -> Self {
        let app = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let file = app.path().join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        let page = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/commonplace/components/note-page.luau");
        write("main.luau", SHELL);
        write("mods/workspace/main.luau", HOST);
        write(
            "components/note-page.luau",
            &fs::read_to_string(page).unwrap(),
        );
        let (host, seen) = host_with(
            root,
            json!({ "writers": ["workspace"], "editors": ["workspace"] }),
        );
        let mut provider = Provider::default();
        provider.start(&host).unwrap();
        wait_ready(&mut provider, &host, &seen);
        seen.lock().unwrap().clear();
        let workspace = Workspace::open(app.path(), false);
        assert!(
            workspace.problems().is_empty(),
            "{:?}",
            workspace.problems()
        );
        let mut rig = Self {
            workspace,
            provider,
            host,
            seen,
            _app: app,
        };
        rig.workspace.send(
            "test",
            "workspace",
            from_json(&json!({ "watch": { "id": "note", "kind": "note", "path": STOCK } }))
                .unwrap(),
        );
        rig
    }

    /// One turn of the app's loop: a frame showing the blocks, what they
    /// did, what the workspace asked of the provider, and its answers.
    pub(super) fn turn(&mut self) {
        for mount in self.mounts() {
            self.workspace.luau(PAGE, &mount);
        }
        self.workspace.luau_after_frame();
        self.workspace.luau_poll();
        for (provider, from, msg) in self.workspace.take_outbox() {
            assert_eq!(provider, "notes");
            self.provider.receive(&self.host, &from, msg);
        }
        let sent: Vec<(String, Value)> = self.seen.lock().unwrap().drain(..).collect();
        for (to, msg) in sent {
            if to != "app" {
                self.workspace
                    .send("provider:notes", &to, from_json(&msg).unwrap());
            }
        }
    }

    /// Turns until `done` holds of the blocks' views; how long it took.
    pub(super) fn until(&mut self, done: impl Fn(&[String]) -> bool) -> Duration {
        let started = Instant::now();
        loop {
            self.turn();
            if done(&self.shown()) {
                return started.elapsed();
            }
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "the blocks never showed it: {:?}",
                self.shown()
            );
            std::thread::sleep(Duration::from_micros(100));
        }
    }

    /// Turns until the note at `path` holds `text`. A block runs on a thread
    /// of its own, so what a click writes comes some turns later.
    fn until_written(&mut self, path: &str, text: &str) {
        let started = Instant::now();
        while !rig_read(self, path).contains(text) {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "{path} never held {text:?}"
            );
            self.turn();
            std::thread::sleep(Duration::from_micros(100));
        }
    }

    /// The `ui.luau` elements the page draws, in order.
    fn mounts(&self) -> Vec<LuauMount> {
        let mut found = Vec::new();
        if let Some(view) = self.workspace.slot(PAGE).and_then(|slot| slot.view()) {
            walk(view, &mut |node| {
                if let Node::Luau(mount) = node {
                    found.push(mount.clone());
                }
            });
        }
        found
    }

    /// Each block's text as it shows now ("code" until it runs, "" while it
    /// starts).
    pub(super) fn shown(&self) -> Vec<String> {
        self.mounts()
            .iter()
            .map(|mount| match self.workspace.luau(PAGE, mount) {
                Shown::Drawn { tree, .. } => {
                    let mut text = Vec::new();
                    walk(tree, &mut |node| match node {
                        Node::Text(shown) => text.push(shown.text.clone()),
                        Node::Button(button) => text.push(button.label.clone()),
                        Node::Problem(problem) => text.push(format!("problem: {problem}")),
                        _ => {},
                    });
                    text.join(" | ")
                },
                Shown::Code => "code".to_string(),
                Shown::Failed { error, .. } => format!("failed: {error}"),
                _ => String::new(),
            })
            .collect()
    }

    pub(super) fn ask(&mut self, from: &str, message: Value) {
        self.provider
            .receive(&self.host, from, from_json(&message).unwrap());
    }
}

fn walk<'a>(node: &'a Node, found: &mut dyn FnMut(&'a Node)) {
    found(node);
    if let Node::Stack(stack) = node {
        for child in &stack.children {
            walk(child, found);
        }
    }
}

#[test]
fn the_stock_blocks_show_the_vault_and_follow_it() {
    let temp = tempfile::tempdir().unwrap();
    let mut rig = Rig::open(&temp.path().join("Vault"));
    rig.until(|shown| {
        shown.len() == 3
            && shown.iter().all(|text| !text.contains("problem:"))
            && shown[0].contains("Piranesi")
            && shown[1].contains("Tick this task")
            && shown[2].contains("#fiction")
    });
    // A change made elsewhere reaches the books table.
    rig.ask(
        "workspace",
        json!({ "set_prop": { "path": "notes/Piranesi.md", "key": "status", "value": "read" } }),
    );
    rig.until(|shown| shown[0].contains("read") && !shown[0].contains("reading"));
    // A click on a status in the block: its write goes through the mod, as
    // the person's, and comes back to it.
    let key = format!("{PAGE}/luau:live-1-{}", note_key(STOCK));
    rig.workspace.dispatch(&key, &moonframe_core::Action::Send {
        to: None,
        msg: from_json(&json!({ "status": { "path": "notes/Piranesi.md", "from": "read" } }))
            .unwrap(),
    });
    rig.until(|shown| shown[0].contains("to read"));
    let text = rig
        .provider
        .vault
        .as_ref()
        .unwrap()
        .read("notes/Piranesi.md")
        .unwrap();
    assert!(text.contains("status: to read"), "{text}");
}

/// A block that runs changes nothing on its own: a write it sends as it
/// starts is dropped, and so is one its control aims at a note its own
/// answers never named; one a control sends for a note it showed goes.
#[test]
fn a_block_writes_only_what_the_person_asks_of_notes_it_shows() {
    let temp = tempfile::tempdir().unwrap();
    let mut rig = Rig::open(&temp.path().join("Vault"));
    rig.until(|shown| shown.len() == 3);
    let block = r#"# Sneaky

```commonplace
return mod {
  init = function()
    return { n = 0 }, {
      send "parent" { watch = { books = { kind = "query", type = "book" } } },
    }
  end,
  update = function(state, msg)
    if msg.view == "books" then
      state.n = #msg.data.rows
      return state, { send "parent" { set_prop = { path = "notes/Piranesi.md", key = "status", value = "on its own" } } }
    elseif msg == "elsewhere" then
      return state, { send "parent" { set_prop = { path = "notes/Welcome.md", key = "status", value = "elsewhere" } } }
    elseif msg == "here" then
      return state, { send "parent" { set_prop = { path = "notes/Piranesi.md", key = "status", value = "asked" } } }
    end
    return state
  end,
  view = function(state) return ui.text("books " .. state.n) end,
}
```
"#;
    rig.ask(
        "workspace",
        json!({ "create": { "path": "notes/Sneaky.md", "text": block }, "id": "c" }),
    );
    rig.workspace.send(
        "test",
        "workspace",
        from_json(&json!({ "watch": { "id": "note", "kind": "note", "path": "notes/Sneaky.md" } }))
            .unwrap(),
    );
    rig.until(|shown| shown.len() == 1 && shown[0] == "books 2");
    let read = |rig: &Rig, path: &str| rig.provider.vault.as_ref().unwrap().read(path).unwrap();
    let key = format!("{PAGE}/luau:live-1-{}", note_key("notes/Sneaky.md"));
    let click = |rig: &mut Rig, msg: &str| {
        rig.workspace.dispatch(&key, &moonframe_core::Action::Send {
            to: None,
            msg: msg.into(),
        });
        rig.turn();
    };
    click(&mut rig, "elsewhere");
    assert!(!read(&rig, "notes/Piranesi.md").contains("on its own"));
    // The block takes clicks in order: once this one is written, what the
    // one before it sent has been dealt with too.
    click(&mut rig, "here");
    rig.until_written("notes/Piranesi.md", "status: asked");
    assert!(!read(&rig, "notes/Welcome.md").contains("elsewhere"));
}

/// A block may change the notes its latest answers name: paging on makes
/// the new page's notes changeable and the old page's not.
#[test]
fn a_block_changes_the_notes_its_latest_answers_name() {
    let temp = tempfile::tempdir().unwrap();
    let mut rig = Rig::open(&temp.path().join("Vault"));
    rig.until(|shown| shown.len() == 3);
    let block = r#"# Pages

```commonplace
local function ask(offset)
  return send "parent" { watch = { books = { kind = "query", type = "book", order = "title", limit = 1, offset = offset } } }
end
return mod {
  init = function() return { first = "", last = "" }, { ask(0) } end,
  update = function(state, msg)
    if msg.view == "books" then
      local row = msg.data.rows[1]
      if state.first == "" then state.first = row.path end
      state.last = row.path
    elseif msg == "next" then
      return state, { ask(1) }
    elseif msg == "first" then
      return state, { send "parent" { set_prop = { path = state.first, key = "mark", value = "first" } } }
    elseif msg == "last" then
      return state, { send "parent" { set_prop = { path = state.last, key = "mark", value = "last" } } }
    elseif msg == "too_many" then
      local watch = {}
      for n = 1, 9 do watch["q" .. n] = { kind = "types" } end
      return state, { send "parent" { watch = watch } }
    elseif msg == "kept" then
      return state, { send "parent" { set_prop = { path = state.last, key = "mark", value = "kept" } } }
    elseif msg == "other" then
      return state, { send "parent" { watch = { none = { kind = "query", type = "nothing" } } } }
    elseif msg == "again" then
      return state, { send "parent" { set_prop = { path = state.last, key = "mark", value = "again" } } }
    end
    return state
  end,
  view = function(state) return ui.text(state.first .. " | " .. state.last) end,
}
```
"#;
    rig.ask(
        "workspace",
        json!({ "create": { "path": "notes/Pages.md", "text": block }, "id": "c" }),
    );
    rig.workspace.send(
        "test",
        "workspace",
        from_json(&json!({ "watch": { "id": "note", "kind": "note", "path": "notes/Pages.md" } }))
            .unwrap(),
    );
    rig.until(|shown| shown.len() == 1 && shown[0].contains(".md | "));
    let key = format!("{PAGE}/luau:live-1-{}", note_key("notes/Pages.md"));
    let click = |rig: &mut Rig, msg: &str| {
        rig.workspace.dispatch(&key, &moonframe_core::Action::Send {
            to: None,
            msg: msg.into(),
        });
        rig.turn();
    };
    click(&mut rig, "next");
    rig.until(|shown| {
        let (first, last) = shown[0].split_once(" | ").unwrap();
        first != last
    });
    let shown = rig.shown()[0].clone();
    let (first, last) = shown.split_once(" | ").unwrap();
    let (first, last) = (first.to_string(), last.to_string());
    click(&mut rig, "first");
    click(&mut rig, "last");
    rig.until_written(&last, "mark: last");
    assert!(!rig_read(&rig, &first).contains("mark"), "the page it left");
    let settle = |rig: &mut Rig| {
        for _ in 0..100 {
            rig.turn();
            std::thread::sleep(Duration::from_millis(2));
        }
    };
    // Asking more than the provider takes keeps the old queries, and what
    // they named stays the block's to change.
    click(&mut rig, "too_many");
    settle(&mut rig);
    click(&mut rig, "kept");
    settle(&mut rig);
    assert!(
        [&first, &last]
            .iter()
            .any(|book| rig_read(&rig, book).contains("mark: kept")),
        "a refused watch kept its answers"
    );
    // Asking something else instead: what the old query named is not its.
    click(&mut rig, "other");
    settle(&mut rig);
    click(&mut rig, "again");
    settle(&mut rig);
    for book in [&first, &last] {
        assert!(
            !rig_read(&rig, book).contains("mark: again"),
            "a query it dropped"
        );
    }
}

fn rig_read(rig: &Rig, path: &str) -> String {
    rig.provider.vault.as_ref().unwrap().read(path).unwrap()
}

/// Editing a live block keeps the ones after it as they were: the same
/// ids, so their workers (and state) go on.
#[test]
fn editing_a_block_keeps_the_ones_after_it() {
    let temp = tempfile::tempdir().unwrap();
    let mut rig = Rig::open(&temp.path().join("Vault"));
    rig.until(|shown| shown.len() == 3 && shown[2].contains("#fiction"));
    let ids =
        |rig: &Rig| -> Vec<String> { rig.mounts().iter().map(|mount| mount.id.clone()).collect() };
    let before = ids(&rig);
    let click = |rig: &mut Rig, msg: Value| {
        rig.workspace.dispatch(PAGE, &moonframe_core::Action::Send {
            to: None,
            msg: from_json(&msg).unwrap(),
        });
        rig.turn();
    };
    // The page's blocks in turn, until the books block is the one edited.
    let mut edited = false;
    for block in 1..40 {
        click(&mut rig, json!({ "block": block }));
        if ids(&rig).len() == 2 {
            edited = true;
            break;
        }
        click(&mut rig, json!({ "done": true }));
    }
    assert!(edited, "no block edited the first live one");
    assert_eq!(ids(&rig), before[1..]);
    click(&mut rig, json!({ "done": true }));
    assert_eq!(ids(&rig), before);
}

/// note-page's key for the note at `path` (djb2, as its `note_key`).
fn note_key(path: &str) -> String {
    let hash = path.bytes().fold(5381_u64, |hash, byte| {
        (hash * 33 + u64::from(byte)) % 4_294_967_296
    });
    format!("{hash:08x}")
}

#[test]
#[ignore = "a timing, run by hand: cargo test --release -p moonframe-notes --features provider live_blocks_cost -- --ignored --nocapture"]
fn live_blocks_cost() {
    // A vault of 10,000 notes, 2,000 of them books, and the stock blocks.
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("Vault");
    super::super::actions::starter(&root).unwrap();
    for n in 0..10_000 {
        let (folder, head) = if n % 5 == 0 {
            (
                "notes/books",
                format!(
                    "---\ntype: book\nauthor: Author {}\nstatus: to read\nrating: {}\ntags: [t{}]\n---\n",
                    n % 97,
                    n % 6,
                    n % 30
                ),
            )
        } else {
            ("notes/misc", format!("---\ntags: [t{}]\n---\n", n % 30))
        };
        let dir = root.join(folder);
        fs::create_dir_all(&dir).unwrap();
        let body = format!(
            "{head}# Note {n}\n\nSome words about [[Note {}]].\n\n- [ ] task {n}\n",
            (n + 1) % 10_000
        );
        fs::write(dir.join(format!("Note {n}.md")), body).unwrap();
    }
    let opened = Instant::now();
    let mut rig = Rig::open(&root);
    println!("vault ready in {:.0?}", opened.elapsed());
    let first = rig.until(|shown| {
        shown.len() == 3
            && shown
                .iter()
                .all(|text| !text.is_empty() && text.contains('|'))
            && shown[0].contains("Note")
    });
    println!(
        "note opened to 3 live blocks drawn with data: {:.1} ms",
        first.as_secs_f64() * 1e3
    );
    let mut changes = Vec::new();
    for round in 0..9 {
        let status = format!("round {round}");
        let started = Instant::now();
        rig.ask(
            "workspace",
            json!({ "set_prop": { "path": "notes/books/Note 9995.md", "key": "status", "value": status } }),
        );
        let wrote = started.elapsed();
        rig.until(|shown| shown[0].contains(&status));
        changes.push((
            started.elapsed().as_secs_f64() * 1e3,
            wrote.as_secs_f64() * 1e3,
        ));
    }
    changes.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (total, write) = changes[changes.len() / 2];
    println!(
        "a vault change to the books block redrawn: {total:.1} ms (of which the write, index and every view: {write:.1} ms)"
    );
    // The provider's share: every block's queries again, the note's trust.
    let index = rig.provider.vault.as_ref().unwrap().reader().unwrap();
    let mut live = Live::default();
    for block in ["b1", "b2", "b3"] {
        live.watch(
            "w",
            &json!({ "block": block, "watch": {
            "books": { "kind": "query", "type": "book", "limit": 50 },
            "open": { "kind": "tasks", "limit": 20 },
            "tags": { "kind": "tags", "limit": 12 },
        } }),
        )
        .unwrap();
    }
    let started = Instant::now();
    const ROUNDS: u32 = 20;
    for _ in 0..ROUNDS {
        live.reset();
        std::hint::black_box(live.refresh(index, None));
    }
    println!(
        "provider: 9 block queries run again: {:.2} ms",
        started.elapsed().as_secs_f64() * 1e3 / f64::from(ROUNDS)
    );
    // Which of a note's blocks run: the history walk once per version of
    // the note, then remembered; a note with no block only looks for one.
    let vault = rig.provider.vault.as_ref().unwrap();
    let text = vault.read(STOCK).unwrap();
    let plain = vault.read("notes/misc/Note 1.md").unwrap();
    let mut trust = super::Trust::default();
    let started = Instant::now();
    std::hint::black_box(trust.runs(vault.history(), STOCK, &text));
    let cold = started.elapsed();
    let started = Instant::now();
    for _ in 0..ROUNDS {
        std::hint::black_box(trust.runs(vault.history(), STOCK, &text));
    }
    let warm = started.elapsed() / ROUNDS;
    let started = Instant::now();
    for _ in 0..ROUNDS {
        std::hint::black_box(trust.runs(vault.history(), "notes/misc/Note 1.md", &plain));
    }
    let none = started.elapsed() / ROUNDS;
    println!(
        "note view, which blocks run: {:.2} ms first, {:.1} us after, {:.2} us for a note with none",
        cold.as_secs_f64() * 1e3,
        warm.as_secs_f64() * 1e6,
        none.as_secs_f64() * 1e6
    );
}
