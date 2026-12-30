#![allow(clippy::unwrap_used)]

use {
    super::*,
    moonframe_providers::{Event, Natives, Providers},
    std::{
        path::Path,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    },
};

fn apps() -> Result<Vec<App>, &'static str> {
    Ok([
        "Notes",
        "System Settings",
        "Visual Studio Code",
        "Code",
        "Zoo",
    ]
    .into_iter()
    .map(|name| App::new(format!("/private/{name}.app"), name.into()).unwrap())
    .collect())
}

fn query(text: &str) -> Value {
    json!({"action":"search", "request":1, "text":text, "offset":0, "refresh":false})
}

fn ask(launcher: &mut Launcher, window: u64, msg: Value) -> Value {
    launcher.answer(window, msg, apps, |_| panic!("unexpected launch"))
}

#[test]
fn only_the_guarded_activity_gets_its_own_search_results() {
    let mut natives = Natives::new();
    let name = "launcher_apps";
    natives.insert(
        name.into(),
        Arc::new(|| {
            Box::new(Launcher {
                apps: Some(apps().unwrap()),
                ..Launcher::default()
            })
        }),
    );
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/launcher");
    let (send, events) = mpsc::channel();
    let mut providers = Providers::start_wanting(
        root.as_path().into(),
        root.join("unused"),
        Arc::new(move |event| {
            let _ = send.send(event);
        }),
        natives,
        Some(Default::default()),
    );
    assert!(!providers.running(name));
    let search = from_json(&query("vsc")).unwrap();
    for from in [
        "launcher",
        "launcher#other",
        "launcher#shown/child#1",
        "window-1#shown",
        "else:launcher#shown",
    ] {
        providers.send_for(name, from, 1, search.clone()).unwrap();
    }
    providers.send(name, OWNER, search.clone()).unwrap();
    providers.send_for(name, OWNER, 2, search).unwrap();
    loop {
        match events.recv_timeout(Duration::from_secs(3)).unwrap() {
            Event::State { .. } => continue,
            Event::Sent {
                to, msg, origin, ..
            } => {
                assert_eq!(origin, Some(2));
                assert_eq!(to, OWNER);
                let page = to_json(&msg);
                assert_eq!(page["rows"][0]["name"], "Visual Studio Code");
                assert!(!page.to_string().contains("/private"));
                assert!(!page.to_string().contains("vsc"));
                break;
            },
            event => panic!("unexpected broadcast or error: {event:?}"),
        }
    }
}

#[test]
fn handles_are_single_use_and_bound_to_the_page_and_window() {
    let mut launcher = Launcher::default();
    let first = ask(&mut launcher, 1, query("code"));
    let open = json!({"request":2,"action":"launch","token":first["rows"][0]["token"]});
    ask(&mut launcher, 2, query("code"));
    assert_eq!(ask(&mut launcher, 2, open.clone())["problem"], STALE);
    for extra in ["args", "path", "command", "url", "exec", "name"] {
        let mut forged = open.clone();
        forged[extra] = "/tmp/fake".into();
        assert!(ask(&mut launcher, 1, forged)["problem"].is_string());
    }
    let opened = launcher.answer(1, open.clone(), apps, |app| {
        assert_eq!(app.id, "/private/Code.app");
        true
    });
    assert_eq!(opened["opened"], "Code");
    assert_eq!(ask(&mut launcher, 1, open)["problem"], STALE);
    let page = ask(&mut launcher, 1, query(""));
    assert_eq!(page["rows"][0]["recent"], true);
    assert_eq!(ask(&mut launcher, 2, query(""))["has_recent"], false);
    let stale = json!({"request":3,"action":"launch","token":page["rows"][0]["token"]});
    ask(&mut launcher, 1, query("s"));
    assert_eq!(ask(&mut launcher, 1, stale)["problem"], STALE);
    ask(&mut launcher, 1, json!({"request":4,"action":"clear"}));
    assert_eq!(ask(&mut launcher, 1, query(""))["has_recent"], false);
}

#[test]
fn pins_rank_first_at_rest_and_failed_opens_never_become_recents() {
    let mut launcher = Launcher::default();
    let page = ask(&mut launcher, 1, query("vsc"));
    let pin = json!({"request":2,"action":"pin","token":page["rows"][0]["token"]});
    assert_eq!(ask(&mut launcher, 1, pin)["changed"], true);
    let page = ask(&mut launcher, 1, query(""));
    assert_eq!(page["rows"][0]["name"], "Visual Studio Code");
    assert_eq!(page["rows"][0]["pinned"], true);
    let page = ask(&mut launcher, 1, query("code"));
    assert_eq!(page["rows"][0]["name"], "Code");
    let open = json!({"request":3,"action":"launch","token":page["rows"][0]["token"]});
    assert!(launcher.answer(1, open, apps, |_| false)["problem"].is_string());
    assert_eq!(ask(&mut launcher, 1, query(""))["has_recent"], false);
}

#[test]
fn only_names_on_the_current_page_can_be_used() {
    let mut launcher = Launcher::default();
    let discover = || {
        Ok((0..25)
            .filter_map(|i| App::new(format!("/app/{i}"), format!("Test {i:02}")))
            .collect())
    };
    let first = launcher.answer(1, query(""), discover, |_| false);
    let mut next = query("");
    next["offset"] = PAGE.into();
    let second = ask(&mut launcher, 1, next);
    assert_eq!(second["rows"][0]["name"], format!("Test {PAGE:02}"));
    for page in [first, second] {
        let open = json!({"request":2,"action":"launch","token":page["rows"][0]["token"]});
        let mut refresh = query("");
        refresh["refresh"] = true.into();
        ask(&mut launcher, 2, refresh);
        assert_eq!(ask(&mut launcher, 1, open)["problem"], STALE);
    }
    assert!(App::new("id".into(), "Spoof\u{202e}me".into()).is_none());
}

#[test]
#[ignore = "release benchmark, synthetic desktop only"]
fn launcher_search_cost() {
    let apps: Vec<_> = (0..2000)
        .filter_map(|i| App::new(format!("fixture-{i}"), format!("Studio Tools {i}")))
        .collect();
    let mut session = Session::default();
    let started = Instant::now();
    for _ in 0..100 {
        for text in ["", "s", "st", "stu", "stl", "tools 1", "123", "zzz"] {
            std::hint::black_box(session.page(&apps, text, 0));
        }
    }
    eprintln!(
        "2,000 apps, rank and build one page: {:?} per query",
        started.elapsed() / 800
    );
}

// GLib caches the XDG folders process-wide. Give the fixture its own test
// process and an empty system data root, without changing the parent's env.
#[cfg(target_os = "linux")]
#[test]
fn launcher_gio_fixture() {
    const CHILD: &str = "MOONFRAME_TEST_LAUNCHER_GIO";
    if std::env::var_os(CHILD).is_some() {
        if linux::gio_available_for_tests() {
            let apps = linux::discover().unwrap();
            assert!(apps.iter().any(|app| app.name == "Test Editor"));
            assert!(!apps.iter().any(|app| app.name == "Hidden Editor"));
        }
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let folder = temp.path().join("applications");
    std::fs::create_dir(&folder).unwrap();
    for (id, title, hidden) in [
        ("editor", "Test Editor", false),
        ("hidden", "Hidden Editor", true),
    ] {
        std::fs::write(folder.join(format!("{id}.desktop")), format!(
            "[Desktop Entry]\nType=Application\nName={title}\nNoDisplay={hidden}\nExec=/bin/false\n"
        )).unwrap();
    }
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .env(CHILD, "1")
        .env("XDG_DATA_HOME", temp.path())
        .env("XDG_DATA_DIRS", temp.path().join("system"))
        .env("XDG_CACHE_HOME", temp.path().join("cache"))
        .arg("launcher_gio_fixture")
        .status()
        .unwrap();
    assert!(status.success());
}
