//! A real Cabinet projection and independent Player workspace. Only the
//! window server handoff (a list of paths) and sound card are simulated.
use {
    super::*,
    crate::desktop::capture_drop,
    moonframe_core::{Node, SHELL, file_drag_paths},
};

fn target(ws: &Workspace, node: &Node) -> Option<(u64, String)> {
    let Node::Stack(stack) = node else {
        return None;
    };
    stack
        .pointer
        .as_ref()
        .and_then(|p| p.desktop_drop_target(ws, SHELL))
        .or_else(|| stack.children.iter().find_map(|n| target(ws, n)))
}

fn status(ws: &mut Workspace, rx: &mpsc::Receiver<Reply>, expected: &str) -> Data {
    assert!(rx.recv_timeout(TIMEOUT).unwrap().deliver(ws));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let state = ws.slot(SHELL).unwrap().state_field("playing").unwrap();
    assert_eq!(
        state.get("state").and_then(Data::as_str),
        Some(expected),
        "{state:?}"
    );
    assert!(!format!("{state:?}").contains("Pacific"));
    state
}

#[test]
fn separate_window_receives_cabinet_drop_and_stops_the_real_peer() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().canonicalize().unwrap();
    let file = dir.join("Pacific with spaces.wav");
    fs::write(
        &file,
        encode_wav(&[samples()], 48_000, BitDepth::Float32).unwrap(),
    )
    .unwrap();
    let source = cabinet(&root, &dir);
    let row = Data::map([
        ("file_drag", true.into()),
        ("move_path", file.to_str().unwrap().into()),
        ("directory", false.into()),
    ]);
    let files = file_drag_paths(&source, "browser", &row).unwrap();
    assert_eq!(files, [(file, false)]);
    let paths: Vec<_> = files.into_iter().map(|(path, _)| path).collect();
    drop(source);
    let player = root.join("examples/player");
    let mut ws = Workspace::open_with(
        Roots::bundled(root.join("app"), vec![], AppLayer {
            path: player.clone(),
            keep: vec![],
        }),
        false,
        None,
    );
    let host = DesktopHost::player(&ws, "browser", capture, play_peer::<true>)
        .unwrap()
        .with_player_drop(player.join("main.luau"), capture_drop);
    let mut session = host.session(&mut ws);
    let (generation, command) = target(&ws, ws.slot(SHELL).unwrap().view().unwrap()).unwrap();
    let (tx, rx) = mpsc::channel();
    session.drop_files(&ws, SHELL, generation, &command, &paths, move |reply| {
        tx.send(reply).unwrap()
    });
    let admitted = status(&mut ws, &rx, "accepted");
    let running = status(&mut ws, &rx, "running");
    assert_eq!(admitted.get("op"), running.get("op"));
    ws.dispatch(SHELL, &Action::Send {
        to: None,
        msg: Data::map([
            ("action", "desktop.cancel".into()),
            ("id", "selection".into()),
        ]),
    });
    let requests = ws.take_requests();
    let [(owner, Request::Desktop(cancel))] = &requests[..] else {
        panic!("{requests:?}")
    };
    assert_eq!(owner, SHELL);
    session.request(&ws, owner, cancel.clone(), |_| {
        panic!("unexpected cancel reply")
    });
    let terminal = status(&mut ws, &rx, "cancelled");
    assert_eq!(terminal.get("op"), admitted.get("op"));
    assert_eq!(terminal.get("busy"), Some(&Data::Bool(false)));
}
