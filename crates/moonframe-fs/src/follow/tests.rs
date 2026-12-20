//! The real Cabinet modules against a real folder: whatever moves, the
//! selection is the same file or nothing.
#![allow(clippy::unwrap_used)]
use {
    crate::{
        Provider,
        dir::scan,
        ui_tests::{cabinet, messages},
    },
    moonframe_core::{Data, Workspace},
    moonframe_providers::to_json,
    serde_json::json,
    std::{fs, path::Path},
};

struct Cabinet {
    provider: Provider,
    app: Workspace,
}

impl Cabinet {
    fn empty(path: &Path) -> Self {
        let mut provider = Provider {
            active: path.into(),
            home: path.into(),
            ..Provider::default()
        };
        provider.writers.insert("browser".into());
        provider.exchange.owner = Some("browser".into());
        let mut cabinet = Self {
            provider,
            app: cabinet(),
        };
        cabinet.app.take_outbox();
        cabinet
    }

    fn new(path: &Path) -> Self {
        let mut cabinet = Self::empty(path);
        cabinet.read();
        cabinet
    }

    /// Show a new listing, before the provider sees the browser's reply.
    fn read(&mut self) {
        for path in self.provider.watched_paths() {
            let listing = scan(&path, || false).unwrap();
            self.provider.cache.store(path, Ok(listing));
        }
        self.show();
    }

    fn show(&mut self) {
        self.app.set_host("fs", self.provider.snapshot());
    }

    /// Deliver what the browser asked for. Returns how many follow requests.
    fn settle(&mut self) -> usize {
        let mut asked = 0;
        for _ in 0..8 {
            let pending = messages(&mut self.app);
            if pending.is_empty() {
                return asked;
            }
            for msg in pending {
                asked += usize::from(msg.get("follow").is_some());
                self.provider
                    .apply_message("browser", &to_json(&msg))
                    .unwrap();
            }
            self.show();
        }
        panic!("message loop");
    }

    fn send(&mut self, msg: impl Into<Data>) {
        self.app.send("browser", "browser", msg.into());
    }

    fn pick(&mut self, path: &Path) {
        let rows = self.rows();
        let index = rows.iter().position(|row| row == path.to_str().unwrap());
        self.send(Data::map([
            ("pick", path.to_str().unwrap().into()),
            ("index", (index.unwrap() as i64 + 1).into()),
        ]));
        self.settle();
        assert_eq!(self.selected().as_deref(), path.to_str());
    }

    fn rows(&mut self) -> Vec<String> {
        let snapshot = self.provider.snapshot();
        let active = self.provider.active.to_str().unwrap();
        let dir = snapshot.get("directories").unwrap().get(active).unwrap();
        let Some(Data::VirtualList(rows)) = dir.get("entries") else {
            panic!("no rows")
        };
        (0..rows.len())
            .map(|i| rows.field(i, "path").unwrap().as_str().unwrap().to_owned())
            .collect()
    }

    fn field(&self, name: &str) -> Data {
        let slot = self.app.slot("browser").unwrap();
        slot.state_field(name).unwrap_or_default()
    }

    fn selected(&self) -> Option<String> {
        self.field("selected").as_str().map(str::to_owned)
    }

    /// The selected path and the row it is bound to agree, or both are gone.
    fn check(&mut self, path: Option<&Path>) {
        let rows = self.rows();
        let path = path.map(|path| path.to_str().unwrap());
        assert_eq!(self.selected().as_deref(), path);
        let index = self.field("index").as_i64();
        let row = index.map(|i| rows[i as usize - 1].as_str());
        assert_eq!(row, path);
        let Data::Map(group) = self.field("selection") else {
            assert!(path.is_none());
            return;
        };
        assert_eq!(group.keys().map(String::as_str).next(), path);
        assert!(group.len() <= 1);
    }
}

#[test]
fn the_selection_follows_inserts_sorts_and_renames() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    for (name, size) in [("b", 30), ("m", 10), ("x", 20)] {
        fs::write(path(name), vec![0; size]).unwrap();
    }
    let mut cabinet = Cabinet::new(dir.path());
    cabinet.pick(&path("m"));
    fs::write(path("a"), "").unwrap();
    cabinet.read();
    assert_eq!(cabinet.settle(), 1);
    cabinet.check(Some(&path("m")));
    // The standing request answers within the same snapshot from now on.
    fs::write(path("c"), "").unwrap();
    cabinet.read();
    cabinet.check(Some(&path("m")));
    assert_eq!(cabinet.settle(), 0);
    cabinet.send(Data::map([("sort", "size".into())]));
    cabinet.settle();
    cabinet.check(Some(&path("m")));
    cabinet.send(Data::map([("sort", "size".into())]));
    cabinet.settle();
    cabinet.check(Some(&path("m")));
    fs::rename(path("m"), path("renamed")).unwrap();
    cabinet.read();
    cabinet.settle();
    cabinet.check(Some(&path("renamed")));
    // Another pick starts over, even though an old answer is still published.
    cabinet.pick(&path("x"));
    fs::write(path("0"), vec![0; 100]).unwrap();
    cabinet.read();
    assert_eq!(cabinet.settle(), 1);
    cabinet.check(Some(&path("x")));
}

#[test]
fn a_replacement_is_never_selected_opened_or_trashed() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    fs::write(path("b"), "chosen").unwrap();
    fs::write(path("c"), "neighbour").unwrap();
    let mut cabinet = Cabinet::new(dir.path());
    cabinet.pick(&path("b"));
    fs::write(path("new"), "replacement").unwrap();
    fs::rename(path("new"), path("b")).unwrap();
    cabinet.read();
    // Commands arrive before the provider has answered.
    let asked = messages(&mut cabinet.app);
    assert!(asked.iter().any(|msg| msg.get("follow").is_some()));
    for command in [
        "open-selected",
        "trash-selected",
        "duplicate-selected",
        "copy-pathnames",
        "open-with",
        "rename-open",
    ] {
        cabinet.send(command);
        assert!(messages(&mut cabinet.app).is_empty(), "{command}");
    }
    assert!(cabinet.field("modal").as_str().is_none());
    for msg in asked {
        cabinet
            .provider
            .apply_message("browser", &to_json(&msg))
            .unwrap();
    }
    cabinet.show();
    cabinet.settle();
    cabinet.check(None);
    cabinet.pick(&path("c"));
    fs::remove_file(path("c")).unwrap();
    cabinet.read();
    cabinet.settle();
    cabinet.check(None);
    cabinet.send("trash-selected");
    assert!(messages(&mut cabinet.app).is_empty());
}

#[test]
fn a_new_pick_wins_over_a_pending_answer() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    for name in ["b", "c"] {
        fs::write(path(name), name).unwrap();
    }
    let mut cabinet = Cabinet::new(dir.path());
    cabinet.pick(&path("b"));
    fs::write(path("a"), "").unwrap();
    cabinet.read();
    cabinet.send(Data::map([
        ("pick", path("c").to_str().unwrap().into()),
        ("index", 3_i64.into()),
    ]));
    cabinet.settle();
    cabinet.check(Some(&path("c")));
}

#[test]
fn expanding_a_folder_above_keeps_the_selected_row() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("child"), "").unwrap();
    let file = dir.path().join("file");
    fs::write(&file, "").unwrap();
    let mut cabinet = Cabinet::new(dir.path());
    cabinet.pick(&file);
    cabinet.send(Data::map([
        ("outline", folder.to_str().unwrap().into()),
        ("index", 1_i64.into()),
    ]));
    cabinet.settle();
    cabinet.read();
    cabinet.settle();
    assert_eq!(cabinet.rows().len(), 3);
    cabinet.check(Some(&file));
}

#[test]
fn only_a_writer_may_ask_and_leaving_the_folder_forgets() {
    let dir = tempfile::tempdir().unwrap();
    let inner = dir.path().join("inner");
    fs::create_dir(&inner).unwrap();
    let mut cabinet = Cabinet::new(dir.path());
    let ask = json!({ "follow": { "request": 1, "id": "1" } });
    let provider = &mut cabinet.provider;
    assert!(provider.apply_message("other", &ask).is_err());
    assert!(provider.follow.asked.is_none());
    provider.apply_message("browser", &ask).unwrap();
    assert!(provider.snapshot().get("follow").unwrap().get("index") == Some(&Data::Nil));
    for malformed in [json!(null), json!({ "request": 2, "id": "zz" })] {
        provider
            .apply_message("browser", &json!({ "follow": malformed }))
            .unwrap();
        assert!(provider.follow.asked.is_none());
    }
    provider.apply_message("browser", &ask).unwrap();
    provider
        .apply_message("browser", &json!({ "open_dir": inner.to_str().unwrap() }))
        .unwrap();
    assert!(provider.follow.asked.is_none());
}

/// The volume records no creation times, so a new file with the old inode and
/// name looks exactly like the selected one. Its rows still show.
#[test]
fn a_moved_row_without_a_creation_time_clears_the_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    fs::write(path("b"), "").unwrap();
    let mut cabinet = Cabinet::new(dir.path());
    let read = |cabinet: &mut Cabinet| {
        let mut listing = scan(dir.path(), || false).unwrap();
        for entry in &mut listing {
            entry.born = 0;
        }
        cabinet.provider.cache.store(dir.path().into(), Ok(listing));
        cabinet.show();
    };
    read(&mut cabinet);
    cabinet.pick(&path("b"));
    fs::write(path("a"), "").unwrap();
    read(&mut cabinet);
    assert_eq!(cabinet.settle(), 1, "asked, and answered");
    assert_eq!(cabinet.rows().len(), 2);
    cabinet.check(None);
    cabinet.pick(&path("b"));
}

#[test]
fn selecting_a_provisional_row_survives_metadata_completion() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    for name in ["b", "c"] {
        fs::write(path(name), name).unwrap();
    }
    let complete = scan(dir.path(), || false).unwrap();
    let provisional: Vec<_> = complete
        .iter()
        .cloned()
        .map(|mut entry| {
            entry.born = 0;
            entry.provisional = true;
            entry.size = None;
            entry.modified = None;
            entry
        })
        .collect();
    let mut partial = provisional.clone();
    if let Some(other) = partial.iter_mut().find(|e| e.name == "c") {
        *other = complete.iter().find(|e| e.name == "c").unwrap().clone();
    }

    let mut cabinet = Cabinet::empty(dir.path());
    assert!(
        cabinet
            .provider
            .cache
            .store_partial(dir.path().into(), provisional)
    );
    cabinet.show();
    cabinet.pick(&path("b"));

    // Another row completes first while the selected row is still provisional.
    assert!(
        cabinet
            .provider
            .cache
            .store_partial(dir.path().into(), partial)
    );
    cabinet.show();
    assert_eq!(cabinet.settle(), 0);
    cabinet.check(Some(&path("b")));

    // Metadata arrives with the same file identity and now carries `born`.
    cabinet
        .provider
        .cache
        .store(dir.path().into(), Ok(complete));
    cabinet.show();
    assert_eq!(cabinet.settle(), 0);
    cabinet.check(Some(&path("b")));

    // Now that the selection carries `born`, later inserts and renames follow it.
    fs::write(path("a"), "").unwrap();
    cabinet.read();
    assert_eq!(cabinet.settle(), 1);
    cabinet.check(Some(&path("b")));
    fs::rename(path("b"), path("renamed")).unwrap();
    cabinet.read();
    cabinet.settle();
    cabinet.check(Some(&path("renamed")));
}

#[test]
fn replacing_a_provisional_row_before_metadata_arrives_clears_selection() {
    let dir = tempfile::tempdir().unwrap();
    let path = |name: &str| dir.path().join(name);
    for name in ["b", "c"] {
        fs::write(path(name), name).unwrap();
    }
    let initial = scan(dir.path(), || false).unwrap();
    let provisional: Vec<_> = initial
        .iter()
        .cloned()
        .map(|mut entry| {
            entry.born = 0;
            entry.provisional = true;
            entry.size = None;
            entry.modified = None;
            entry
        })
        .collect();

    // Replacing the file during the metadata pass changes its ID; fail closed.
    let mut cabinet = Cabinet::empty(dir.path());
    assert!(
        cabinet
            .provider
            .cache
            .store_partial(dir.path().into(), provisional)
    );
    cabinet.show();
    cabinet.pick(&path("b"));
    fs::write(path("new"), "replacement").unwrap();
    fs::rename(path("new"), path("b")).unwrap();
    cabinet.read();
    cabinet.settle();
    cabinet.check(None);
    cabinet.send("trash-selected");
    assert!(messages(&mut cabinet.app).is_empty());

    // A provisional row with unknown ID (fallback volume) never adopts a real ID.
    let complete = scan(dir.path(), || false).unwrap();
    let zero_id: Vec<_> = complete
        .iter()
        .cloned()
        .map(|mut entry| {
            entry.id = 0;
            entry.born = 0;
            entry.provisional = true;
            entry.size = None;
            entry.modified = None;
            entry
        })
        .collect();
    let mut fallback = Cabinet::empty(dir.path());
    assert!(
        fallback
            .provider
            .cache
            .store_partial(dir.path().into(), zero_id)
    );
    fallback.show();
    fallback.pick(&path("b"));
    fallback
        .provider
        .cache
        .store(dir.path().into(), Ok(complete));
    fallback.show();
    assert_eq!(fallback.settle(), 0);
    fallback.check(None);
}
