//! Drive the native provider through its real manifest, event sink and files.
use {
    super::*,
    moonframe_providers::{Event, Kind, Manifest, Start, from_json},
    std::sync::{Arc, Mutex},
};

const SHOWN: &str = "documents#shown";

fn settings() -> Value {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/plugins/documents/providers/library");
    let manifest = Manifest::load("library", &dir).unwrap();
    assert_eq!(manifest.kind, Kind::Native);
    assert_eq!(manifest.start, Start::OnDemand);
    manifest.settings
}

struct App {
    provider: Provider,
    host: Handle,
    events: Arc<Mutex<Vec<(String, Value)>>>,
}

impl App {
    fn start(fixture: &Fixture, settings: &Value) -> Self {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&events);
        let host = Handle::new(
            "library",
            &fixture.folder,
            from_json(settings).unwrap(),
            Arc::new(move |event| {
                let entry = match event {
                    Event::Published { data, .. } => ("app.library".to_owned(), to_json(&data)),
                    Event::Sent { to, msg, .. } => (to, to_json(&msg)),
                    Event::Failed { problem, .. } => panic!("{problem}"),
                    _ => return,
                };
                sink.lock().unwrap().push(entry);
            }),
        );
        let mut provider = Provider::default();
        provider.start_in(&host, fixture.folder.clone()).unwrap();
        Self {
            provider,
            host,
            events,
        }
    }

    fn send(&mut self, from: &str, msg: &Value) {
        self.provider
            .receive(&self.host, from, from_json(msg).unwrap());
    }

    fn take(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    fn snapshot(&self) -> Value {
        let events = self.take();
        let [(to, msg)] = events.as_slice() else {
            panic!("{events:?}")
        };
        assert_eq!(to, SHOWN);
        msg["library"].clone()
    }
}

#[test]
fn only_the_guarded_instance_can_watch_or_act() {
    let fixture = Fixture::new();
    fixture.write("Other", "# Another private document");
    fs::write(fixture.trash().join("Old.md"), "Private trash").unwrap();
    let settings = settings();
    for key in ["readers", "writers"] {
        assert_eq!(settings[key], json!(["documents", SHOWN]));
    }
    let mut app = App::start(&fixture, &settings);
    assert_eq!(app.take(), [(
        "app.library".into(),
        json!({"available": true})
    )]);
    assert!(!app.provider.needs_tick());
    app.send(SHOWN, &json!({"watch": true}));
    assert!(app.provider.needs_tick());
    let first = app.snapshot();
    assert!(first["folder"].is_string());
    for other in [
        "window-1#shown",
        "documents#copy",
        "documents#shown/child",
        "shell",
    ] {
        for message in [
            json!({"watch": true}),
            json!({"open": "Draft"}),
            json!({"new": true}),
            json!({"save": {"opened": opened(&first), "text": "Overwrite"}}),
            json!({"favorite": "Draft"}),
            json!({"trash_current": true}),
            json!({"trash": "Draft"}),
            json!({"purge": "Old"}),
            json!({"restore": "Old"}),
        ] {
            app.send(other, &message);
        }
    }
    assert!(app.take().is_empty());
    assert!(fixture.journals().is_empty());
    app.send(SHOWN, &json!({"watch": true}));
    assert_eq!(app.snapshot(), first);
    assert_eq!(fixture.text("Draft"), "Original draft");
}

#[test]
fn a_read_only_watch_never_executes_an_attached_action() {
    let fixture = Fixture::new();
    let mut app = App::start(
        &fixture,
        &json!({"readers":[SHOWN], "writers":["elsewhere"]}),
    );
    app.take();
    app.send(SHOWN, &json!({"watch":true, "trash":"Draft"}));
    assert_eq!(app.snapshot()["current"]["text"], "Original draft");
    for from in [SHOWN, "elsewhere"] {
        app.send(from, &json!({"trash":"Draft"}));
    }
    assert!(app.take().is_empty());
    assert_eq!(fixture.text("Draft"), "Original draft");

    for denied in [json!([]), json!("anyone")] {
        let mut app = App::start(&fixture, &json!({"readers": denied}));
        assert_eq!(app.take(), [(
            "app.library".into(),
            json!({"available": true})
        )]);
        app.send(SHOWN, &json!({"watch":true}));
        app.send(SHOWN, &json!({"new":true}));
        assert!(app.take().is_empty());
        assert_eq!(fixture.matching("", "md").len(), 1);
    }
}

#[test]
fn folio_still_publishes_and_accepts_its_mods() {
    let fixture = Fixture::new();
    let mut app = App::start(&fixture, &json!({}));
    let events = app.take();
    let [(to, library)] = events.as_slice() else {
        panic!()
    };
    assert_eq!(to, "app.library");
    assert_eq!(library["current"]["text"], "Original draft");
    app.send(
        "editor",
        &json!({"save":{"opened":opened(library),"text":"Folio edit"}}),
    );
    let update = app.take();
    assert_eq!(update[0].1["current"]["text"], "Original draft");
    app.send("documents", &json!({"new":true}));
    assert_eq!(fixture.text("Draft"), "Folio edit");
}

#[test]
fn private_drafts_survive_remount_debounce_and_a_crash() {
    let fixture = Fixture::new();
    let mut app = App::start(&fixture, &settings());
    app.take();
    app.send(SHOWN, &json!({"watch":true}));
    let first = app.snapshot();
    app.send(SHOWN, &json!({"new":true}));
    let draft = app.snapshot();
    let name = draft["current"]["id"].as_str().unwrap();
    app.send(
        SHOWN,
        &json!({"save":{"opened":opened(&first), "text":"late"}}),
    );
    assert!(fixture.journals().is_empty());
    let save = |text| json!({"save":{"opened":opened(&draft),"text":text}});
    app.send(SHOWN, &save("# New title"));
    assert!(app.take().is_empty());
    assert_eq!(fixture.text(name), "# ");
    app.send(SHOWN, &json!({"watch":true}));
    assert_eq!(app.snapshot()["current"]["text"], "# New title");
    app.send(SHOWN, &save("# Revised title"));
    app.provider.library.as_mut().unwrap().typed -= QUIET;
    app.provider.tick(&app.host);
    assert_eq!(app.snapshot()["current"]["text"], "# Revised title");
    assert_eq!(fixture.text(name), "# Revised title");
    assert!(fixture.journals().is_empty());

    app.send(SHOWN, &save("# Recovered"));
    app.provider.library.take().unwrap().kill();
    let mut restarted = App::start(&fixture, &settings());
    restarted.take();
    restarted.send(SHOWN, &json!({"watch":true}));
    assert_eq!(restarted.snapshot()["current"]["text"], "# Recovered");
    assert_eq!(fixture.text(name), "# Recovered");
    assert!(fixture.journals().is_empty());
}

#[test]
fn a_journal_failure_is_private_and_a_retry_clears_it() {
    let fixture = Fixture::new();
    let mut app = App::start(&fixture, &settings());
    app.take();
    app.send(SHOWN, &json!({"watch":true}));
    let draft = app.snapshot();
    let save = json!({"save":{"opened":opened(&draft),"text":"Retry this edit"}});
    let journal = app
        .provider
        .library
        .as_ref()
        .unwrap()
        .folder
        .journal
        .clone();
    fs::create_dir(&journal).unwrap();
    app.send(SHOWN, &save);
    let events = app.take();
    let [(to, msg)] = events.as_slice() else {
        panic!("{events:?}")
    };
    assert_eq!(to, SHOWN);
    assert!(msg["library_error"].is_string());
    assert_eq!(fixture.text("Draft"), "Original draft");
    app.send(SHOWN, &json!({"watch":true}));
    let refreshed = app.snapshot();
    assert_eq!(refreshed["current"]["text"], "Retry this edit");
    assert!(refreshed["save_error"].is_string());
    fs::remove_dir(&journal).unwrap();
    // No further keystrokes or save requests.
    app.provider.library.as_mut().unwrap().typed -= QUIET;
    app.provider.tick(&app.host);
    let saved = app.snapshot();
    assert_eq!(saved["current"]["text"], "Retry this edit");
    assert!(saved.get("save_error").is_none());
    assert_eq!(fixture.text("Draft"), "Retry this edit");
}

#[test]
fn last_reader_leaving_stops_scans_but_finishes_the_write() {
    let fixture = Fixture::new();
    let mut app = App::start(&fixture, &settings());
    app.take();
    app.send(SHOWN, &json!({"watch":true}));
    let token = opened(&app.snapshot());
    app.send(SHOWN, &json!({"save":{"opened":token,"text":"Last edit"}}));
    app.send(
        "documents#shown/documents-presence#screen",
        &json!({"watch":false}),
    );
    assert!(app.provider.needs_tick());
    app.provider.library.as_mut().unwrap().typed -= QUIET;
    app.provider.tick(&app.host);
    assert_eq!(fixture.text("Draft"), "Last edit");
    assert!(app.take().is_empty());
    assert!(!app.provider.needs_tick());
    assert_eq!(app.provider.next_tick(), None);
    app.send(SHOWN, &json!({"watch":true}));
    assert_ne!(opened(&app.snapshot()), token);
}

#[test]
fn trash_can_preview_a_namesake_and_restore_it_without_replacing_the_live_one() {
    let fixture = Fixture::new();
    fs::write(fixture.trash().join("Draft.md"), "Old draft").unwrap();
    let mut app = App::start(&fixture, &settings());
    app.take();
    app.send(SHOWN, &json!({"watch":true}));
    app.snapshot();
    app.send(SHOWN, &json!({"open":"Draft","trashed":true}));
    let trash = app.snapshot();
    assert_eq!(trash["current"]["text"], "Old draft");
    assert_eq!(trash["current"]["trashed"], true);
    app.send(SHOWN, &json!({"restore":"Draft"}));
    assert_eq!(app.snapshot()["current"]["trashed"], false);
    assert_eq!(fixture.text("Draft"), "Original draft");
    assert_eq!(fixture.text("Draft (2)"), "Old draft");
    app.send(SHOWN, &json!({"favorite":"Draft"}));
    assert!(
        app.snapshot()["documents"]
            .as_array()
            .unwrap()
            .iter()
            .any(|doc| doc["id"] == "Draft" && doc["favorite"] == true)
    );
    app.send(SHOWN, &json!({"trash":"Draft"}));
    app.snapshot();
    app.send(SHOWN, &json!({"purge":"Draft"}));
    assert_eq!(ids(&app.snapshot()), ["Draft (2)"]);
}

#[test]
#[ignore = "manual timing of journal and refresh versus journal alone"]
fn typing_cost() {
    let fixture = Fixture::new();
    for n in 0..200 {
        fixture.write(&format!("Document {n}"), "# A title\nA line of text.\n");
    }
    for (label, policy) in [("Folio", json!({})), ("Simple", settings())] {
        let mut app = App::start(&fixture, &policy);
        app.send(SHOWN, &json!({"watch":true}));
        app.send(SHOWN, &json!({"open":"Draft"}));
        let token = app.take().pop().unwrap().1;
        let opened = if policy.get("readers").is_some() {
            opened(&token["library"])
        } else {
            opened(&token)
        };
        let mut samples = Vec::new();
        for i in 0..30 {
            app.take();
            let msg = json!({"save":{"id":"Draft","opened":opened,"text":format!("Line {i}")}});
            let start = Instant::now();
            app.send(SHOWN, &msg);
            samples.push(start.elapsed());
        }
        samples.sort();
        println!("{label} median per edit {:?}", samples[samples.len() / 2]);
    }
}

#[test]
fn a_second_editor_cannot_overwrite_the_first_before_or_after_debounce() {
    let fixture = Fixture::new();
    let mut app = App::start(&fixture, &settings());
    app.take();
    app.send(SHOWN, &json!({"watch":true}));
    let first = opened(&app.snapshot());
    let other = "documents";
    app.send(other, &json!({"watch":true}));
    app.take();
    let save = |token: &str, text: &str| json!({"save":{"opened":token,"text":text}});
    app.send(SHOWN, &save(&first, "first edit"));
    app.send(SHOWN, &save(&first, "latest edit"));
    app.send(other, &save(&first, "stale draft"));
    app.provider.library.as_mut().unwrap().typed -= QUIET;
    app.provider.tick(&app.host);
    assert_eq!(fixture.text("Draft"), "latest edit");
    let notifications: std::collections::BTreeMap<_, _> = app.take().into_iter().collect();
    let fresh = &notifications[other]["library"];
    assert_eq!(fresh["current"]["text"], "latest edit");
    assert_eq!(opened(&notifications[SHOWN]["library"]), first);
    assert_ne!(opened(fresh), first);
    app.send(other, &save(&first, "still stale"));
    assert!(fixture.journals().is_empty());
    app.send(other, &save(&opened(fresh), "continued"));
    app.send(SHOWN, &save(&first, "late"));
    app.provider.library.as_mut().unwrap().typed -= QUIET;
    app.provider.tick(&app.host);
    assert_eq!(fixture.text("Draft"), "continued");
}

#[test]
fn two_windows_with_the_same_activity_have_distinct_edit_authority() {
    let mut access = access::Access::default();
    let a = Some(1).into();
    let b = Some(2).into();
    access.watch(a, SHOWN);
    access.watch(b, SHOWN);
    let initial = access.opening(a, SHOWN, "draft").unwrap();
    access.edited(a, SHOWN);
    assert_eq!(access.opening(a, SHOWN, "draft").unwrap(), initial);
    assert_ne!(access.opening(b, SHOWN, "draft").unwrap(), initial);
    access.unwatch(a, "");
    assert!(access.opening(a, SHOWN, "draft").is_none());
    assert!(access.opening(b, SHOWN, "draft").is_some());
}
