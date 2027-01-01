#![allow(clippy::unwrap_used)]

use {
    super::*,
    moonframe_providers::{Event, Providers},
    std::{
        sync::{Arc, mpsc},
        time::Duration,
    },
};

const OWNER: &str = "data-sources#shown";
const NAME: &str = "data_sources";
fn request(v: Value) -> Data {
    from_json(&v).unwrap()
}

#[test]
fn only_the_guarded_picker_receives_its_page_in_its_own_window() {
    let dir = tempfile::tempdir().unwrap();
    let picked = dir.path().join("picked.csv");
    fs::write(&picked, "city,cost\nSeoul,4\nRome,7").unwrap();
    given::give(OWNER, &picked.canonicalize().unwrap());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/data-sources");
    let (send, events) = mpsc::channel();
    let mut providers = Providers::start_wanting(
        root.as_path().into(),
        dir.path().join("build"),
        Arc::new(move |event| {
            let _ = send.send(event);
        }),
        crate::natives::natives(&crate::app::Windows::default()),
        Some(Default::default()),
    );
    assert!(!providers.running(NAME));
    let open = request(json!({"action":"open","path":picked}));
    for from in [
        "window-1#shown",
        "data-sources#other",
        "data-sources#shown/child#one",
        "other:data-sources",
    ] {
        providers.send_for(NAME, from, 9, open.clone()).unwrap();
    }
    providers.send(NAME, OWNER, open.clone()).unwrap();
    providers.send_for(NAME, OWNER, 7, open).unwrap();
    let receive = |window| loop {
        match events.recv_timeout(Duration::from_secs(5)).unwrap() {
            Event::State { .. } => continue,
            Event::Sent {
                provider,
                to,
                msg,
                origin,
            } => {
                assert_eq!(provider, NAME);
                assert_eq!(to, OWNER);
                assert_eq!(origin, Some(window));
                break to_json(&msg);
            },
            other => panic!("unexpected provider event: {other:?}"),
        }
    };
    let opened = receive(7);
    assert_eq!(opened["page"]["rows"][0][0], "Seoul", "{opened}");
    assert!(!opened.to_string().contains(dir.path().to_str().unwrap()));
    let page = request(json!({"action":"page","table":1,"projection":[2],"limit":1,"offset":1}));
    providers.send_for(NAME, OWNER, 8, page.clone()).unwrap();
    assert_eq!(receive(8)["problem"], MISSING);
    fs::write(&picked, "city,cost\nCairo,9").unwrap();
    providers.send_for(NAME, OWNER, 7, page.clone()).unwrap();
    assert_eq!(receive(7)["page"]["rows"], json!([["7"]]));
    providers
        .send_for(NAME, OWNER, 7, request(json!({"action":"refresh"})))
        .unwrap();
    assert_eq!(receive(7)["page"]["rows"], json!([["Cairo", "9"]]));
    given::give(OWNER, &picked.canonicalize().unwrap());
    providers
        .send_for(
            NAME,
            OWNER,
            8,
            request(json!({"action":"open","path":picked})),
        )
        .unwrap();
    assert_eq!(receive(8)["page"]["rows"], json!([["Cairo", "9"]]));
    providers
        .send_for(NAME, "", 8, request(json!({"closed":true})))
        .unwrap();
    providers.send_for(NAME, OWNER, 8, page.clone()).unwrap();
    assert_eq!(receive(8)["problem"], MISSING);
    providers
        .send_for(NAME, OWNER, 7, request(json!({"action":"refresh"})))
        .unwrap();
    assert_eq!(receive(7)["page"]["rows"], json!([["Cairo", "9"]]));
    providers
        .send_for(NAME, OWNER, 7, request(json!({"action":"close"})))
        .unwrap();
    assert_eq!(receive(7)["closed"], true);
    providers.send_for(NAME, OWNER, 7, page).unwrap();
    assert_eq!(receive(7)["problem"], MISSING);
}

#[test]
fn no_ambient_or_folder_grant_or_unchecked_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sheet.csv");
    fs::write(&path, "id\n1").unwrap();
    let real = path.canonicalize().unwrap();
    given::give("window-1", &real);
    assert!(picked_snapshot(OWNER, &path).is_err());
    given::give(OWNER, real.parent().unwrap());
    assert!(picked_snapshot(OWNER, &path).is_err());
    let mut browser = Browser::default();
    for value in [
        json!({"action":"open","path":path,"sql":"SELECT 1"}),
        json!({"action":"page","path":path,"table":1,"limit":10,"offset":0}),
        json!({"action":"page","table":"SELECT 1","limit":10,"offset":0}),
        json!({"action":"refresh","path":path}),
    ] {
        assert_eq!(
            browser.handle(1, OWNER, request(value)).unwrap_err(),
            "Invalid data request."
        );
    }
}

#[cfg(unix)]
#[test]
fn a_replaced_selection_cannot_read_a_symlink_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source.csv");
    let other = dir.path().join("secret.csv");
    fs::write(&path, "item\npublic").unwrap();
    fs::write(&other, "item\nprivate").unwrap();
    given::give(OWNER, &path.canonicalize().unwrap());
    let mut browser = Browser::default();
    browser
        .handle(1, OWNER, request(json!({"action":"open","path":path})))
        .unwrap();
    fs::remove_file(&path).unwrap();
    std::os::unix::fs::symlink(&other, &path).unwrap();
    assert_eq!(
        browser
            .handle(1, OWNER, request(json!({"action":"refresh"})))
            .unwrap_err(),
        DENIED
    );
}

#[test]
fn a_live_database_is_not_silently_opened_without_its_journal() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("report.sqlite");
    fs::write(dir.path().join("report.sqlite-wal"), "pending").unwrap();
    assert!(standalone(&path).is_err());
}

#[test]
fn the_installed_activity_is_guarded_and_opens_only_its_picked_database() {
    use {
        crate::packages::plugins::{Agreed, managed},
        moonframe_core::{Action, AppLayer, Request as AppRequest, Roots, Workspace},
    };
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let user = tempfile::tempdir().unwrap();
    let own = user.path();
    let plugin = managed(own, &[root.join("examples/plugins/data-sources")], &[])
        .unwrap()
        .remove(0);
    assert_eq!(plugin.id, "bundled/data-sources");
    let asks = plugin.asks(own, &[]).unwrap();
    assert!(!asks.is_empty());
    assert!(plugin.turn(own, &[], Some(&Agreed::default())).is_err());
    assert!(!plugin.place(own).exists());
    plugin
        .turn(
            own,
            &[],
            Some(&Agreed {
                asks: &asks,
                ..Default::default()
            }),
        )
        .unwrap();
    let roots = Roots::profile(
        root.join("app"),
        [root.join("examples/projects"), plugin.place(own)],
        Some(AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        own.to_owned(),
    );
    let mut ws = Workspace::open(roots, false);
    assert!(
        ws.plugin_turned_on(&plugin.place(own)),
        "{:?}",
        ws.problems()
    );
    assert!(ws.slot(OWNER).is_some());
    ws.take_outbox();
    ws.take_requests();
    ws.dispatch_press(OWNER, &Action::Send {
        to: None,
        msg: "pick".into(),
    });
    let (owner, picker) = ws
        .take_requests()
        .into_iter()
        .find_map(|(from, request)| {
            if let AppRequest::Pick(picker) = request {
                Some((from, picker))
            } else {
                None
            }
        })
        .unwrap();
    assert_eq!(owner, OWNER);
    let file = own.join("report.db");
    {
        let db = moonframe_store::Store::open(&file).unwrap();
        db.save_state("example", &Data::from("local value"));
        db.flush();
    }
    let bytes = fs::read(&file).unwrap();
    given::give(&owner, &file.canonicalize().unwrap());
    ws.send("app:pick", &owner, picker.answer(Some(vec![file.clone()])));
    let (provider, from, message) = ws
        .take_outbox()
        .into_iter()
        .find(|(to, ..)| to == NAME)
        .unwrap();
    assert_eq!(from, OWNER);
    let mut browser = Browser::default();
    let answer = browser.handle(1, &from, message).unwrap();
    assert!(answer.to_string().contains("local value"), "{answer}");
    ws.send(&format!("provider:{provider}"), &owner, request(answer));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.dispatch_press(OWNER, &Action::Send {
        to: None,
        msg: request(json!({"submit": true,"value":"example"})),
    });
    let (_, from, query) = ws
        .take_outbox()
        .into_iter()
        .find(|(to, ..)| to == NAME)
        .unwrap();
    let answer = browser.handle(1, &from, query).unwrap();
    assert!(answer.to_string().contains("local value"));
    ws.send(&format!("provider:{provider}"), &owner, request(answer));
    assert_eq!(fs::read(&file).unwrap(), bytes);
    ws.send("shell", &owner, Data::from("refresh"));
    assert!(
        ws.problems()
            .iter()
            .any(|(_, e)| e.to_string().contains("guarded"))
    );
    assert!(ws.take_outbox().iter().all(|(to, ..)| to != NAME));
}
