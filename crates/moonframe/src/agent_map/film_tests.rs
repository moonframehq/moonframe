#![allow(clippy::unwrap_used)]

use {
    super::*,
    gpui_kit::{AppContext as _, TestAppContext},
    moonframe_agent_map::{Board, view::AgentMapView},
    std::{fs::Permissions, os::unix::fs::PermissionsExt as _},
};

const BOARD: &str = r#"{"from":0,"at":86400000,"links":[],"agents":[
    {"id":"one","title":"Tidy the index","project":"notes","app":"Pi","runs":[[1000,60000]]},
    {"id":"two","parent":"one","title":"Read the links","project":"notes","app":"Pi","runs":[[20000,-1]]}]}"#;

/// The shortest there is, of a small board.
fn film(cx: &mut TestAppContext) -> Film {
    cx.update(gpui_kit::init);
    let view = cx.new(AgentMapView::new);
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.set_board(Arc::new(Board::read(BOARD).unwrap()), cx);
            view.set_speed(50.0);
            view.film(true, cx)
        })
    })
}

#[gpui_kit::test]
fn it_is_an_mp4_that_replaces_what_was_there(cx: &mut TestAppContext) {
    let film = film(cx);
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("Agents.mp4");
    std::fs::write(&to, "before").unwrap();
    // Private, as what takes its place must be.
    std::fs::set_permissions(&to, Permissions::from_mode(0o600)).unwrap();
    let mut last = 0.0;
    write(film, &to, &AtomicBool::new(false), |part| {
        assert!(part > last && part <= 1.0);
        last = part;
    })
    .unwrap();
    assert_eq!(last, 1.0);
    assert_eq!(to.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let bytes = std::fs::read(&to).unwrap();
    let find = |name: &[u8]| bytes.windows(name.len()).position(|part| part == name);
    assert_eq!(find(b"ftyp"), Some(4));
    assert!(find(b"avc1").is_some(), "H.264");
    assert!(find(b"moov") < find(b"mdat"), "it plays as it loads");
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[gpui_kit::test]
fn stopped_it_leaves_what_was_there(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("Agents.mp4");
    std::fs::write(&to, "before").unwrap();
    // As it begins, and once only the encoder has work left.
    for (film, at) in [(film(cx), 0.0), (film(cx), 1.0)] {
        let stop = AtomicBool::new(false);
        let done = write(film, &to, &stop, |part| {
            stop.store(part >= at, Ordering::Relaxed);
        });
        assert!(done.is_err());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "before");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
