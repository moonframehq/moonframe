use super::*;

fn store(dir: &tempfile::TempDir, app: &str) -> Store {
    Store::open(&dir.path().join("own/memories.sqlite"), app).unwrap()
}

fn new(text: &str) -> New<'_> {
    New {
        text,
        ..New::default()
    }
}

fn texts(found: Vec<Memory>) -> Vec<String> {
    found.into_iter().map(|memory| memory.text).collect()
}

#[test]
fn an_app_sees_its_own_and_those_for_every_app() {
    let dir = tempfile::tempdir().unwrap();
    let (mut simple, mut other) = (store(&dir, "simple"), store(&dir, "other"));
    let (own, _) = simple.add(new("Checklists by day"), 1).unwrap();
    let every = New {
        every: true,
        ..new("No mushrooms")
    };
    simple.add(every, 2).unwrap();
    other.add(new("Dark timeline"), 3).unwrap();
    assert_eq!(texts(simple.list(9).unwrap()), [
        "No mushrooms",
        "Checklists by day"
    ]);
    assert_eq!(texts(other.list(9).unwrap()), [
        "Dark timeline",
        "No mushrooms"
    ]);
    assert_eq!(simple.count().unwrap(), 2);
    // Nor finds, changes or forgets another's.
    assert!(other.search("checklists", 9).unwrap().is_empty());
    assert!(other.get(own).is_err());
    assert!(other.change(own, Change::default(), 4).is_err());
    assert!(other.forget(own, 4).is_err());
    simple.forget(own, 4).unwrap();
    assert!(other.restore(own).is_err());
}

#[test]
fn a_search_wants_every_word_else_any() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir, "simple");
    for text in ["Takes the train to Évora", "Runs on Tuesday", "Train sets"] {
        store.add(new(text), 1).unwrap();
    }
    let found = |text: &str| texts(store.search(text, 9).unwrap());
    assert_eq!(found("train evo"), ["Takes the train to Évora"]);
    assert_eq!(found("tuesday hotel"), ["Runs on Tuesday"]);
    assert_eq!(found("train").len(), 2);
    assert!(found("hotel").is_empty() && found("\"*").is_empty());
}

#[test]
fn a_search_follows_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir, "simple");
    let (id, _) = store.add(new("Likes tea"), 1).unwrap();
    let change = Change {
        text: Some("Likes\ncoffee"),
        ..Change::default()
    };
    store.change(id, change, 2).unwrap();
    assert!(store.search("tea", 9).unwrap().is_empty());
    assert_eq!(texts(store.search("coffee", 9).unwrap()), ["Likes coffee"]);
    store.forget(id, 3).unwrap();
    assert!(store.search("coffee", 9).unwrap().is_empty());
    store.restore(id).unwrap();
    assert_eq!(store.search("coffee", 9).unwrap().len(), 1);
}

#[test]
fn the_same_words_are_kept_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir, "simple");
    let (id, fresh) = store.add(new("Likes tea"), 1).unwrap();
    assert!(fresh);
    assert_eq!(store.add(new("likes  TEA"), 2).unwrap(), (id, false));
    // Forgotten, it is said anew.
    store.forget(id, 3).unwrap();
    assert!(store.add(new("Likes tea"), 4).unwrap().1);
}

#[test]
fn the_pinned_come_first_and_stay_few() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir, "simple");
    let long = |letter: &str| letter.repeat(words::LONGEST);
    let most = usize::try_from(PINNED).unwrap() / words::LONGEST;
    for index in 0..most {
        let text = long(&char::from(b'a' + index as u8).to_string());
        let pinned = New {
            pinned: true,
            ..new(&text)
        };
        store.add(pinned, 1).unwrap();
    }
    let (id, _) = store.add(new("newest"), 9).unwrap();
    let pin = |pinned| Change {
        pinned: Some(pinned),
        ..Change::default()
    };
    assert!(store.change(id, pin(true), 10).is_err());
    let listed = store.list(50).unwrap();
    assert_eq!(listed.last().unwrap().id, id);
    store.change(listed[0].id, pin(false), 10).unwrap();
    store.change(id, pin(true), 10).unwrap();
    // Pinning made it no newer.
    assert_eq!(store.get(id).unwrap().updated, 9);
}

#[test]
fn what_was_forgotten_goes_for_good_later() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir, "simple");
    let (id, _) = store.add(new("Likes tea"), 1).unwrap();
    store.forget(id, 100).unwrap();
    store.sweep(100 + KEPT).unwrap();
    store.restore(id).unwrap();
    store.forget(id, 100).unwrap();
    store.sweep(101 + KEPT).unwrap();
    assert!(store.restore(id).is_err());
}

#[cfg(unix)]
#[test]
fn the_file_is_the_users_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let _store = store(&dir, "simple");
    let mode = std::fs::metadata(dir.path().join("own/memories.sqlite"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
}
