use super::*;

/// Each on its own, as most of the tests want them.
impl Store {
    fn add(&self, new: New, now: i64) -> Told<(i64, bool)> {
        self.write(|store| store.add(new, now))
    }

    fn change(&self, id: i64, change: Change, now: i64) -> Told<()> {
        self.write(|store| store.change(id, change, now))
    }

    fn forget(&self, id: i64, now: i64) -> Told<()> {
        self.write(|store| store.forget(id, now))
    }

    fn restore(&self, id: i64) -> Told<()> {
        self.write(|store| store.restore(id))
    }
}

fn store(dir: &tempfile::TempDir, app: &str) -> Store {
    Store::open(&dir.path().join("own/memories.sqlite"), app).unwrap()
}

fn new(text: &str) -> New<'_> {
    New {
        text,
        ..New::default()
    }
}

fn by_agent(text: &str) -> New<'_> {
    New {
        writer: Some("claude"),
        ..new(text)
    }
}

fn texts(found: Vec<Memory>) -> Vec<String> {
    found.into_iter().map(|memory| memory.text).collect()
}

#[test]
fn an_app_sees_its_own_and_those_for_every_app() {
    let dir = tempfile::tempdir().unwrap();
    let (simple, other) = (store(&dir, "simple"), store(&dir, "other"));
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
    assert!(other.search("checklists", 9, false).unwrap().is_empty());
    assert!(other.get(own).is_err());
    assert!(other.change(own, Change::default(), 4).is_err());
    assert!(other.forget(own, 4).is_err());
    simple.forget(own, 4).unwrap();
    assert!(other.restore(own).is_err());
}

#[test]
fn a_search_wants_every_word_else_any() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir, "simple");
    for text in ["Takes the train to Évora", "Runs on Tuesday", "Train sets"] {
        store.add(new(text), 1).unwrap();
    }
    let found = |text: &str| texts(store.search(text, 9, false).unwrap());
    assert_eq!(found("train evo"), ["Takes the train to Évora"]);
    assert_eq!(found("tuesday hotel"), ["Runs on Tuesday"]);
    assert_eq!(found("train").len(), 2);
    assert!(found("hotel").is_empty() && found("\"*").is_empty());
    // The words of a name may be apart, or not all there.
    assert_eq!(found("to_train"), ["Takes the train to Évora"]);
    assert_eq!(found("tuesday_hotel"), ["Runs on Tuesday"]);
    // A symbol the index leaves out does not loosen the search.
    assert_eq!(found("train evora \u{1f170}"), ["Takes the train to Évora"]);
    // What the search language would read as its own is a word like others.
    assert_eq!(found("tuesday OR NOT"), ["Runs on Tuesday"]);
    assert_eq!(found("runs AND (tuesday"), ["Runs on Tuesday"]);
    assert_eq!(found("text:tuesday"), ["Runs on Tuesday"]);
}

#[test]
fn a_search_follows_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir, "simple");
    let (id, _) = store.add(new("Likes tea"), 1).unwrap();
    let change = Change {
        text: Some("Likes\ncoffee"),
        ..Change::default()
    };
    store.change(id, change, 2).unwrap();
    assert!(store.search("tea", 9, false).unwrap().is_empty());
    assert_eq!(texts(store.search("coffee", 9, false).unwrap()), [
        "Likes coffee"
    ]);
    store.forget(id, 3).unwrap();
    assert!(store.search("coffee", 9, false).unwrap().is_empty());
    store.restore(id).unwrap();
    assert_eq!(store.search("coffee", 9, false).unwrap().len(), 1);
}

#[test]
fn the_same_words_are_kept_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir, "simple");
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
    let store = store(&dir, "simple");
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
    let store = store(&dir, "simple");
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

#[test]
fn what_an_agent_saves_waits_for_the_user() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir, "simple");
    let (id, _) = store.add(by_agent("Likes tea"), 1).unwrap();
    assert!(store.get(id).unwrap().waiting);
    assert!(store.search("tea", 9, false).unwrap().is_empty());
    assert_eq!(store.search("tea", 9, true).unwrap().len(), 1);
    // The user saying the same keeps it.
    assert_eq!(store.add(new("likes tea"), 2).unwrap(), (id, false));
    assert!(!store.get(id).unwrap().waiting);
    assert_eq!(store.get(id).unwrap().writer.as_deref(), Some("claude"));
    // An agent can't fill the list.
    for index in 0..WAITING {
        store.add(by_agent(&format!("Fact {index}")), 3).unwrap();
    }
    assert!(store.add(by_agent("One more"), 3).is_err());
    assert!(store.add(new("Mine"), 3).unwrap().1);
}

#[test]
fn a_correction_replaces_once_it_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir, "simple");
    let every = New {
        every: true,
        ..new("Likes tea")
    };
    let (old, _) = store.add(every, 1).unwrap();
    let correction = |text| New {
        writer: Some("claude"),
        replaces: Some(old),
        ..new(text)
    };
    let (refused, _) = store.add(correction("Hates tea"), 2).unwrap();
    store.forget(refused, 3).unwrap();
    assert_eq!(texts(store.search("tea", 9, false).unwrap()), ["Likes tea"]);
    let (kept, _) = store.add(correction("Likes green tea"), 4).unwrap();
    store.change(kept, Change::default(), 5).unwrap();
    assert_eq!(texts(store.list(9).unwrap()), ["Likes green tea"]);
    // It is for the apps the old one was for.
    assert_eq!(store.get(kept).unwrap().app, None);

    // One pinned meanwhile stays.
    let late = New {
        replaces: Some(kept),
        ..correction("Likes coffee")
    };
    let (late, _) = store.add(late, 6).unwrap();
    let pin = Change {
        pinned: Some(true),
        ..Change::default()
    };
    store.change(kept, pin, 7).unwrap();
    store.change(late, Change::default(), 8).unwrap();
    assert_eq!(store.list(9).unwrap().len(), 2);
}

#[test]
fn a_correction_to_what_another_says_leaves_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir, "simple");
    let correct = |old, text| {
        let new = New {
            replaces: Some(old),
            ..by_agent(text)
        };
        store.add(new, 2).unwrap()
    };
    let keep = |id| store.change(id, Change::default(), 3).unwrap();
    let (tea, _) = store.add(new("Likes tea"), 1).unwrap();
    let coffee = New {
        every: true,
        pinned: true,
        ..new("Likes coffee")
    };
    store.add(coffee, 1).unwrap();
    let (id, fresh) = correct(tea, "Likes coffee");
    assert!(fresh);
    assert_eq!(correct(tea, "Likes coffee"), (id, false));
    keep(id);
    // It is as the one that said so was.
    let list = store.list(9).unwrap();
    assert_eq!(list.len(), 1);
    assert!(list[0].id == id && list[0].pinned && list[0].app.is_none());

    // Only the case differs.
    let (runs, _) = store.add(new("likes runs"), 4).unwrap();
    assert_eq!(correct(runs, "likes runs"), (runs, false));
    let (id, _) = correct(runs, "Likes runs");
    keep(id);
    assert_eq!(texts(store.list(9).unwrap()), [
        "Likes coffee",
        "Likes runs"
    ]);

    // Pinned for this app, it is not told to every app for that.
    let own = New {
        pinned: true,
        ..new("Eats late")
    };
    store.add(own, 5).unwrap();
    let every = New {
        every: true,
        ..new("Eats early")
    };
    let (early, _) = store.add(every, 5).unwrap();
    let (id, _) = correct(early, "Eats late");
    keep(id);
    assert!(!store.get(id).unwrap().pinned);
    assert_eq!(store.search("eats", 9, true).unwrap().len(), 2);
}

#[test]
fn what_was_forgotten_comes_back_only_if_there_is_room() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir, "simple");
    let most = usize::try_from(PINNED).unwrap() / words::LONGEST;
    let mut ids = Vec::new();
    for index in 0..=most {
        let text = char::from(b'a' + index as u8)
            .to_string()
            .repeat(words::LONGEST);
        let pinned = New {
            pinned: true,
            ..new(&text)
        };
        if index == most {
            store.forget(ids[0], 2).unwrap();
        }
        ids.push(store.add(pinned, 1).unwrap().0);
    }
    assert!(store.restore(ids[0]).is_err());
    store.forget(ids[1], 3).unwrap();
    store.restore(ids[0]).unwrap();
    assert!(store.get(ids[0]).unwrap().pinned);
    // Again, as another window might, is no error.
    store.restore(ids[0]).unwrap();
}

#[test]
fn apps_that_write_at_once_keep_each_others_changes() {
    let dir = tempfile::tempdir().unwrap();
    let (simple, other) = (store(&dir, "simple"), store(&dir, "other"));
    let every = New {
        every: true,
        ..new("Likes tea")
    };
    let (id, _) = simple.add(every, 1).unwrap();
    assert!(other.moved().unwrap() && !other.moved().unwrap());
    // What one reads stays so until it wrote: the other waits its turn.
    let pin = std::thread::scope(|scope| {
        let pinning = simple
            .write(|simple| {
                let was = simple.get(id)?;
                let pinning = scope.spawn(|| {
                    let other = store(&dir, "other");
                    let pin = Change {
                        pinned: Some(true),
                        ..Change::default()
                    };
                    other.change(id, pin, 2)
                });
                std::thread::sleep(Duration::from_millis(50));
                assert!(!was.pinned && !simple.get(id)?.pinned);
                let text = Change {
                    text: Some("Likes coffee"),
                    ..Change::default()
                };
                simple.change(id, text, 3)?;
                Ok(pinning)
            })
            .unwrap();
        pinning.join().unwrap()
    });
    pin.unwrap();
    let kept = simple.get(id).unwrap();
    assert!(kept.pinned && kept.text == "Likes coffee");
    // One that fails leaves nothing behind.
    let failed: Told<()> = simple.write(|simple| {
        simple.forget(id, 4)?;
        Err("no".to_owned())
    });
    assert!(failed.is_err() && simple.get(id).is_ok());
}
