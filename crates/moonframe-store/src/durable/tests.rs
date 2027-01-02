use {
    super::*,
    crate::Store,
    moonframe_core::{Persist as _, Workspace},
    serde_json::json,
    std::{
        sync::mpsc::{self, Receiver},
        time::Duration,
    },
    tempfile::TempDir,
};

const APP: &str = "received:app";
const DEALS: &str = "mod:received:app#shown/record-views#deals";
const EXPENSES: &str = "mod:received:app#shown/record-views#expenses";
/// Long past what any of these takes.
const SOON: Duration = Duration::from_secs(10);

fn folder() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("state.sqlite");
    (dir, path)
}

fn parts(of: Value) -> BTreeMap<String, Value> {
    serde_json::from_value(of).unwrap()
}

fn seed() -> BTreeMap<String, Value> {
    parts(json!({
        "#shown": { "tab": "deals" },
        "#shown/record-views#deals": { "rows": ["New Company"] },
        "#shown/record-views#expenses": { "rows": ["Train"] },
    }))
}

fn rows(name: &str) -> Data {
    Data::Map([("rows".to_owned(), Data::List(vec![Data::from(name)]))].into())
}

fn start(path: &Path, seed: &BTreeMap<String, Value>) -> DurablePersist {
    let mut store = DurableStore::open(path).unwrap();
    store.initialize(APP, seed).unwrap();
    store.preload().unwrap()
}

fn finishing(handle: &DurableHandle) -> Receiver<SaveStatus> {
    let (done, finished) = mpsc::channel();
    handle.finish(move |status| done.send(status).unwrap());
    finished
}

fn finish(persist: DurablePersist) {
    let finished = finishing(&persist.handle());
    assert_eq!(finished.recv_timeout(SOON), Ok(SaveStatus::Saved));
}

fn following(handle: &DurableHandle) -> Receiver<SaveStatus> {
    let (tell, told) = mpsc::channel();
    handle.subscribe(move |status| drop(tell.send(status.clone())));
    told
}

/// Waits for a failure, and its reason.
fn failure(told: &Receiver<SaveStatus>) -> String {
    loop {
        if let SaveStatus::Failed { reason } = told.recv_timeout(SOON).unwrap() {
            return reason;
        }
    }
}

fn until_saved(told: &Receiver<SaveStatus>) {
    while told.recv_timeout(SOON).unwrap() != SaveStatus::Saved {}
}

/// From now on, a commit that saved a state fails at the `COMMIT` itself:
/// triggers leave a row whose foreign key is checked only then.
fn break_commits(path: &Path) {
    let broken = "CREATE TABLE parent (id INTEGER PRIMARY KEY);
         CREATE TABLE child (id INTEGER REFERENCES parent DEFERRABLE INITIALLY DEFERRED);
         CREATE TRIGGER added AFTER INSERT ON state BEGIN INSERT INTO child VALUES (1); END;
         CREATE TRIGGER changed AFTER UPDATE ON state BEGIN INSERT INTO child VALUES (1); END;";
    let connection = Connection::open(path).unwrap();
    connection.execute_batch(broken).unwrap();
}

fn mend_commits(path: &Path) {
    let connection = Connection::open(path).unwrap();
    connection
        .execute_batch("DROP TRIGGER added; DROP TRIGGER changed;")
        .unwrap();
}

/// What another look at the file finds.
fn on_disk(path: &Path, key: &str) -> Option<String> {
    let connection = Connection::open(path).unwrap();
    connection
        .query_row("SELECT value FROM state WHERE key = ?1", [key], |row| {
            row.get(0)
        })
        .ok()
}

#[test]
fn every_part_is_there_before_it_was_ever_opened() {
    let (_dir, path) = folder();
    let mut store = DurableStore::open(&path).unwrap();
    assert_eq!(store.initialize(APP, &seed()).unwrap(), Initialized::Seeded);
    assert_eq!(
        store.initialize(APP, &seed()).unwrap(),
        Initialized::AlreadyInitialized
    );
    let persist = store.preload().unwrap();
    assert_eq!(persist.state(DEALS), Some(rows("New Company")));
    assert_eq!(persist.state(EXPENSES), Some(rows("Train")));
    assert_eq!(
        persist.states_with_prefix("mod:received:app").len(),
        seed().len()
    );
    assert_eq!(persist.handle().status(), SaveStatus::Saved);
}

#[test]
fn an_update_with_another_seed_changes_nothing() {
    let (_dir, path) = folder();
    let persist = start(&path, &seed());
    persist.save_state(DEALS, &rows("Finch Coffee"));
    persist.forget_states("mod:received:app#shown/record-views#expenses");
    finish(persist);

    let update = parts(json!({
        "#shown/record-views#deals": { "rows": ["Other"] },
        "#shown/record-views#expenses": { "rows": ["Other"] },
        "#shown/record-views#new": { "rows": ["Other"] },
    }));
    let persist = start(&path, &update);
    assert_eq!(persist.state(DEALS), Some(rows("Finch Coffee")));
    assert_eq!(persist.state(EXPENSES), None);
    assert_eq!(
        persist.state("mod:received:app#shown/record-views#new"),
        None
    );
}

#[test]
fn an_update_keeps_the_first_values_of_a_part_never_opened() {
    let (_dir, path) = folder();
    finish(start(&path, &seed()));
    let update = parts(json!({ "#shown/record-views#expenses": { "rows": ["Other"] } }));
    let persist = start(&path, &update);
    assert_eq!(persist.state(EXPENSES), Some(rows("Train")));
}

#[test]
fn starting_without_a_seed_counts_as_started() {
    let (_dir, path) = folder();
    finish(start(&path, &BTreeMap::new()));
    assert_eq!(start(&path, &seed()).state(DEALS), None);
}

#[test]
fn an_interrupted_start_leaves_nothing_and_can_be_repeated() {
    let (_dir, path) = folder();
    let mut store = DurableStore::open(&path).unwrap();
    // No room for the last part.
    let pages: i64 = store
        .connection
        .pragma_query_value(None, "page_count", |row| row.get(0))
        .unwrap();
    let limit = |store: &DurableStore, pages: i64| {
        let set = format!("PRAGMA max_page_count = {pages}");
        store.connection.query_row(&set, [], |_| Ok(())).unwrap();
    };
    limit(&store, pages + 2);
    let mut large = seed();
    large.insert("#zlast".to_owned(), json!("x".repeat(100_000)));
    assert!(matches!(
        store.initialize(APP, &large),
        Err(Error::Write(_))
    ));
    assert_eq!(on_disk(&path, DEALS), None);
    limit(&store, 1_000_000);

    // Written whole, then refused at the commit.
    break_commits(&path);
    assert!(matches!(
        store.initialize(APP, &large),
        Err(Error::Write(_))
    ));
    assert_eq!(on_disk(&path, DEALS), None);
    mend_commits(&path);
    drop(store);

    let mut store = DurableStore::open(&path).unwrap();
    assert_eq!(store.initialize(APP, &large).unwrap(), Initialized::Seeded);
    assert!(on_disk(&path, DEALS).is_some());
}

#[test]
fn a_part_that_is_none_or_holds_too_much_is_refused_whole() {
    let (_dir, path) = folder();
    let mut store = DurableStore::open(&path).unwrap();
    for wrong in ["mod:x", "shown", "#", "/record-views"] {
        let parts = parts(json!({ "#shown": {}, wrong: {} }));
        let refused = store.initialize(APP, &parts);
        assert!(matches!(refused, Err(Error::Part(part)) if part == wrong));
    }
    let deep = (0..100).fold(json!(1), |inner, _| json!([inner]));
    let refused = store.initialize(APP, &parts(json!({ "#shown": deep })));
    assert!(matches!(refused, Err(Error::TooLarge(_))));
    assert_eq!(store.initialize(APP, &seed()).unwrap(), Initialized::Seeded);
}

#[test]
fn data_without_a_marker_is_left_alone() {
    let (_dir, path) = folder();
    let ordinary = Store::open(&path).unwrap();
    ordinary.save_state(DEALS, &rows("Mine"));
    ordinary.flush();
    drop(ordinary);
    let mut store = DurableStore::open(&path).unwrap();
    assert!(matches!(
        store.initialize(APP, &seed()),
        Err(Error::Unmarked)
    ));
    assert!(matches!(store.preload(), Err(Error::Uninitialized)));
    assert_eq!(on_disk(&path, DEALS).unwrap(), r#"{"rows":["Mine"]}"#);
}

#[test]
fn a_value_that_cannot_be_read_is_an_error_and_stays() {
    let (_dir, path) = folder();
    finish(start(&path, &seed()));
    let other = Connection::open(&path).unwrap();
    other
        .execute("UPDATE state SET value = '{\"rows\": [' WHERE key = ?1", [
            DEALS,
        ])
        .unwrap();
    let read = DurableStore::open(&path).unwrap().preload();
    assert!(matches!(read, Err(Error::Unreadable(key)) if key == DEALS));
    assert_eq!(on_disk(&path, DEALS).unwrap(), "{\"rows\": [");

    other.execute_batch("DROP TABLE topics").unwrap();
    other
        .execute("DELETE FROM state WHERE key = ?1", [DEALS])
        .unwrap();
    let read = DurableStore::open(&path).unwrap().preload();
    assert!(matches!(read, Err(Error::Read(_))));
}

#[test]
fn a_file_that_is_no_database_is_an_error_and_stays() {
    let (_dir, path) = folder();
    let bytes = b"not a database, but someone's all the same".repeat(200);
    std::fs::write(&path, &bytes).unwrap();
    assert!(DurableStore::open(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn a_newer_database_is_refused() {
    let (_dir, path) = folder();
    finish(start(&path, &seed()));
    let newer = crate::MIGRATIONS.len() + 1;
    Connection::open(&path)
        .unwrap()
        .execute_batch(&format!("PRAGMA user_version = {newer}"))
        .unwrap();
    assert!(matches!(DurableStore::open(&path), Err(Error::Newer(_))));
    assert!(on_disk(&path, DEALS).is_some());
}

#[test]
fn a_file_that_cannot_be_written_is_refused() {
    let (_dir, path) = folder();
    finish(start(&path, &seed()));
    let allowed = std::fs::metadata(&path).unwrap().permissions();
    let mut denied = allowed.clone();
    denied.set_readonly(true);
    std::fs::set_permissions(&path, denied).unwrap();
    // Root writes to it all the same.
    let denies = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .is_err();
    let opened = DurableStore::open(&path);
    std::fs::set_permissions(&path, allowed).unwrap();
    assert_eq!(opened.is_err(), denies);
}

#[test]
fn a_full_disk_keeps_the_edits_until_there_is_room() {
    let (_dir, path) = folder();
    let mut store = DurableStore::open(&path).unwrap();
    store.initialize(APP, &seed()).unwrap();
    // A file as large as it may be, with what someone could delete.
    store
        .connection
        .execute_batch("CREATE TABLE filler (x); INSERT INTO filler VALUES (zeroblob(400000));")
        .unwrap();
    let pages: i64 = store
        .connection
        .pragma_query_value(None, "page_count", |row| row.get(0))
        .unwrap();
    store
        .connection
        .query_row(&format!("PRAGMA max_page_count = {pages}"), [], |_| Ok(()))
        .unwrap();
    let persist = store.preload().unwrap();
    let handle = persist.handle();
    let told = following(&handle);

    let long = "x".repeat(100_000);
    persist.save_state(DEALS, &rows(&long));
    assert!(failure(&told).contains("full"));
    // One made since waits with it, though it would fit.
    persist.save_state(EXPENSES, &rows("Taxi"));
    assert!(matches!(handle.status(), SaveStatus::Failed { .. }));
    assert_eq!(persist.state(DEALS), Some(rows(&long)));
    assert_eq!(on_disk(&path, EXPENSES).unwrap(), r#"{"rows":["Train"]}"#);

    handle.retry();
    assert!(failure(&told).contains("full"));
    Connection::open(&path)
        .unwrap()
        .execute_batch("DROP TABLE filler")
        .unwrap();
    handle.retry();
    until_saved(&told);
    drop((persist, handle));
    let persist = start(&path, &BTreeMap::new());
    assert_eq!(persist.state(DEALS), Some(rows(&long)));
    assert_eq!(persist.state(EXPENSES), Some(rows("Taxi")));
}

#[test]
fn a_failed_final_commit_keeps_the_store_open_to_finish_again() {
    let (_dir, path) = folder();
    let persist = start(&path, &seed());
    let handle = persist.handle();
    break_commits(&path);
    persist.save_state(DEALS, &rows("Finch Coffee"));
    for _ in 0..2 {
        let answer = finishing(&handle).recv_timeout(SOON).unwrap();
        assert!(matches!(answer, SaveStatus::Failed { .. }));
    }
    assert_eq!(
        on_disk(&path, DEALS).unwrap(),
        r#"{"rows":["New Company"]}"#
    );

    // Open as before: an edit since is saved with the one that waited.
    persist.save_state(EXPENSES, &rows("Taxi"));
    mend_commits(&path);
    assert_eq!(finishing(&handle).recv_timeout(SOON), Ok(SaveStatus::Saved));
    assert_eq!(
        on_disk(&path, DEALS).unwrap(),
        r#"{"rows":["Finch Coffee"]}"#
    );
    assert_eq!(on_disk(&path, EXPENSES).unwrap(), r#"{"rows":["Taxi"]}"#);
    // Closed: a late edit is refused, and another finish answers at once.
    persist.save_state(DEALS, &rows("Late"));
    assert_eq!(persist.state(DEALS), Some(rows("Finch Coffee")));
    assert_eq!(finishing(&handle).try_recv(), Ok(SaveStatus::Saved));
}

#[test]
fn discarding_closes_with_what_was_last_saved() {
    let (_dir, path) = folder();
    let persist = start(&path, &seed());
    let handle = persist.handle();
    let told = following(&handle);
    break_commits(&path);
    persist.save_state(DEALS, &rows("Finch Coffee"));
    failure(&told);
    handle.discard();
    assert_eq!(finishing(&handle).recv_timeout(SOON), Ok(SaveStatus::Saved));
    mend_commits(&path);
    let persist = start(&path, &BTreeMap::new());
    assert_eq!(persist.state(DEALS), Some(rows("New Company")));
}

#[test]
fn a_close_nobody_can_retry_says_that_it_failed() {
    let (_dir, path) = folder();
    let persist = start(&path, &seed());
    break_commits(&path);
    persist.save_state(DEALS, &rows("Finch Coffee"));
    let finished = finishing(&persist.handle());
    drop(persist);
    let status = finished.recv_timeout(SOON).unwrap();
    assert!(matches!(status, SaveStatus::Failed { .. }));
}

#[test]
fn a_commit_clears_only_the_edits_it_wrote() {
    let (_dir, path) = folder();
    let persist = start(&path, &seed());
    let handle = persist.handle();
    // Holds the first commit until a newer edit is in.
    let other = Connection::open(&path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let told = following(&handle);
    persist.save_state(DEALS, &rows("Older"));
    assert_eq!(told.recv_timeout(SOON), Ok(SaveStatus::Saving));
    persist.save_state(DEALS, &rows("Newer"));
    other.execute_batch("COMMIT").unwrap();
    assert_eq!(told.recv_timeout(SOON), Ok(SaveStatus::Saved));
    assert_eq!(on_disk(&path, DEALS).unwrap(), r#"{"rows":["Newer"]}"#);
}

#[test]
fn saving_what_is_kept_already_writes_nothing() {
    let (_dir, path) = folder();
    let persist = start(&path, &seed());
    persist.save_state(DEALS, &rows("New Company"));
    assert_eq!(persist.handle().status(), SaveStatus::Saved);
}

#[test]
fn topics_and_deletions_are_kept() {
    let (_dir, path) = folder();
    let persist = start(&path, &seed());
    persist.save_topic("filter", &Data::from("open"));
    persist.forget_states("mod:received:app#shown/");
    persist.save_state(EXPENSES, &rows("Taxi"));
    let read = persist.prefix_reader().unwrap();
    finish(persist);
    assert_eq!(read(APP), BTreeMap::new());

    let persist = start(&path, &BTreeMap::new());
    assert_eq!(
        persist.topics(),
        [("filter".to_owned(), Data::from("open"))].into()
    );
    let left: Vec<_> = persist.states_with_prefix("mod:").into_keys().collect();
    assert_eq!(left, ["mod:received:app#shown", EXPENSES]);
}

#[test]
fn a_window_starts_from_its_seed_and_reopens_as_it_was_left() {
    const WINDOW: &str = r#"
        local tally = use "tally"
        return mod {
            init = function(previous) return previous or { open = false } end,
            update = function(state) state.open = true end,
            view = function(state)
                return ui.column { state.open and tally { id = "t" } or ui.text("closed") }
            end,
        }"#;
    const TALLY: &str = r#"
        return component {
            title = "Tally",
            init = function(previous) return previous or { count = 0 } end,
            update = function(state) state.count += 1 end,
            build = function(_, state) return ui.text(`count {state.count}`) end,
        }"#;
    const SHELL: &str = r#"return mod {
        view = function() return ui.mount { "received:app", id = "shown" } end,
    }"#;
    const SHOWN: &str = "received:app#shown";
    const CHILD: &str = "received:app#shown/tally#t";

    let (dir, path) = folder();
    let app = dir.path().join("app");
    let window = dir.path().join("content/window");
    std::fs::create_dir_all(app.join("components")).unwrap();
    std::fs::create_dir_all(&window).unwrap();
    std::fs::write(app.join("main.luau"), SHELL).unwrap();
    std::fs::write(app.join("components/tally.luau"), TALLY).unwrap();
    std::fs::write(window.join("main.luau"), WINDOW).unwrap();
    let entries = moonframe_core::entries::Entries::default();
    entries.add_received("app", window).unwrap();
    let open = |seed: Value| {
        let persist = start(&path, &parts(seed));
        let handle = persist.handle();
        let roots = entries.apply(app.as_path().into());
        let workspace = Workspace::open_with(roots, false, Some(Box::new(persist)));
        (workspace, handle)
    };
    let shows = |workspace: &Workspace, text: &str| {
        let drawn = workspace.slot(CHILD).unwrap().view().unwrap();
        assert!(format!("{drawn:?}").contains(text), "{drawn:?}");
    };

    // Left with the child never drawn, which an update then must not change.
    let (mut workspace, handle) = open(json!({ "#shown/tally#t": { "count": 5 } }));
    assert!(workspace.slot(CHILD).is_none());
    workspace.flush();
    assert_eq!(finishing(&handle).recv_timeout(SOON), Ok(SaveStatus::Saved));

    let (mut workspace, handle) = open(json!({ "#shown/tally#t": { "count": 90 } }));
    workspace.send(SHOWN, SHOWN, "open".into());
    shows(&workspace, "count 5");
    workspace.send(CHILD, CHILD, "add".into());
    workspace.flush();
    assert_eq!(finishing(&handle).recv_timeout(SOON), Ok(SaveStatus::Saved));

    let (workspace, _) = open(json!({}));
    shows(&workspace, "count 6");
}
