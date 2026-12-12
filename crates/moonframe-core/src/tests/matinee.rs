//! Exercise the real player mod through its provider and host protocols.
use {
    crate::{AppLayer, Data, Request, Roots, WindowRequest, Workspace, tests::Memory},
    std::path::Path,
};

fn roots() -> Roots {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    Roots::bundled(root.join("app"), vec![], AppLayer {
        path: root.join("examples/matinee"),
        keep: vec![],
    })
}

fn player() -> Workspace {
    let mut app = Workspace::open_with(roots(), false, None);
    app.send("player", "shell", fields(&[("screen", "player".into())]));
    app.take_outbox();
    app
}

fn fields(entries: &[(&str, Data)]) -> Data {
    Data::Map(
        entries
            .iter()
            .map(|(key, value)| (key.to_string(), value.clone()))
            .collect(),
    )
}

fn input(app: &mut Workspace, msg: Data) -> Vec<Data> {
    app.send("player", "player", msg);
    assert!(app.problems().is_empty(), "{:?}", app.problems());
    app.take_outbox()
        .into_iter()
        .filter(|(provider, ..)| provider == "engine")
        .map(|(_, _, msg)| msg)
        .collect()
}

#[test]
fn hover_and_drag_only_seek_on_release() {
    let mut app = player();
    app.set_host(
        "engine",
        fields(&[
            ("state", "paused".into()),
            ("file", "test.mkv".into()),
            ("duration", 100.into()),
        ]),
    );
    let hover = |x: f64| {
        fields(&[
            ("scrub", true.into()),
            ("duration", 100.into()),
            ("phase", "hover".into()),
            ("x", x.into()),
        ])
    };
    let drag = |phase: &str| {
        fields(&[
            ("scrub", true.into()),
            ("duration", 100.into()),
            ("phase", phase.into()),
            ("value", 64.5.into()),
        ])
    };
    let preview = |at| fields(&[("preview", at)]);
    assert_eq!(input(&mut app, hover(0.25)), [preview(25.into())]);
    assert!(input(&mut app, hover(0.251)).is_empty());
    assert_eq!(input(&mut app, drag("leave")), [preview(false.into())]);
    assert_eq!(input(&mut app, drag("down")), [preview(64.into())]);
    assert!(input(&mut app, drag("move")).is_empty());
    assert!(input(&mut app, drag("leave")).is_empty());
    assert_eq!(input(&mut app, drag("up")), [
        preview(false.into()),
        fields(&[("seek", 64.5.into())])
    ]);
}

#[test]
fn prepared_titles_stay_private_and_media_commands_follow_the_queue() {
    let mut app = player();
    let publish = |app: &mut Workspace, extra: &[(&str, Data)]| {
        let mut values = vec![
            ("state", "paused".into()),
            ("file", "/Movies/Film.mkv".into()),
            ("duration", 100.into()),
            ("position", 35.5.into()),
        ];
        values.extend_from_slice(extra);
        app.set_host("engine", fields(&values));
        app.take_requests()
            .into_iter()
            .find_map(|(owner, request)| match request {
                Request::NowPlaying(info) if owner == "player" => Some(info),
                _ => None,
            })
            .unwrap()
    };
    let media = |name: &str| fields(&[("media", name.into())]);
    assert!(publish(&mut app, &[("prepared", "item".into())]).is_none());
    assert!(input(&mut app, media("play")).is_empty());
    let paused = publish(&mut app, &[("next", "Film 2".into())]).unwrap();
    assert_eq!(paused.title, "Film.mkv");
    assert_eq!((paused.position, paused.rate), (35.5, 0.));
    assert!(paused.next);
    assert_eq!(input(&mut app, media("next")), [Data::from("next")]);
    let playing = publish(&mut app, &[
        ("state", "playing".into()),
        ("preferences", fields(&[("speed", 1.5.into())])),
        (
            "media",
            fields(&[("chapters", Data::List(vec![fields(&[("start", 0.into())])]))]),
        ),
    ])
    .unwrap();
    assert_eq!(playing.rate, 1.5);
    assert!(playing.next && playing.previous);
    for name in ["play", "pause", "toggle"] {
        assert_eq!(input(&mut app, media(name)), [Data::from(name)]);
    }
    assert_eq!(input(&mut app, media("previous")), [Data::from(
        "previous-chapter"
    )]);
    assert_eq!(input(&mut app, media("next")), [Data::from("next-chapter")]);
    assert_eq!(input(&mut app, media("backward")), [fields(&[(
        "skip",
        (-10).into()
    )])]);
    assert_eq!(input(&mut app, media("forward")), [fields(&[(
        "skip",
        10.into()
    )])]);
    assert_eq!(
        input(
            &mut app,
            fields(&[("media", "seek".into()), ("position", 42.5.into())])
        ),
        [fields(&[("seek", 42.5.into())])]
    );
    assert!(publish(&mut app, &[("state", "ended".into())]).is_none());
    assert!(input(&mut app, media("toggle")).is_empty());
}

#[test]
fn floating_window_and_paused_session_survive_reload_but_not_relaunch() {
    let memory = Memory::default();
    let launch = || Workspace::open_with(roots(), false, Some(Box::new(memory.clone())));
    let open = |app: &mut Workspace| {
        input(app, "mini".into());
        assert!(app.take_requests().iter().any(
            |(_, request)| matches!(request, Request::Window(WindowRequest::Open {name, closed, ..})
                if name == "mini" && *closed == Some(Data::from("returned")))
        ));
    };
    let close = |app: &mut Workspace, message: &str| {
        input(app, message.into());
        assert!(app.take_requests().iter().any(|(_, request)|
            matches!(request, Request::Window(WindowRequest::Close(name)) if name == "mini")));
        input(app, "returned".into());
    };
    let mut app = launch();
    app.set_host(
        "engine",
        fields(&[
            ("state", "paused".into()),
            ("file", "Film".into()),
            ("duration", 30.into()),
            ("position", 10.into()),
            ("next", "Sequel".into()),
        ]),
    );
    open(&mut app);
    app.reload();
    assert!(app.take_requests().iter().any(|(_, request)|
        matches!(request, Request::NowPlaying(Some(item)) if item.position == 10. && item.rate == 0.)));
    assert_eq!(input(&mut app, fields(&[("media", "next".into())])), [
        Data::from("next")
    ]);
    close(&mut app, "mini");
    open(&mut app);
    app.reload();
    close(&mut app, "leaving");
    app.set_host(
        "engine",
        fields(&[("state", "paused".into()), ("file", "Film".into())]),
    );
    open(&mut app);
    app.flush();
    drop(app);
    let mut restarted = launch();
    assert!(
        !restarted
            .take_requests()
            .iter()
            .any(|(_, request)| matches!(request, Request::NowPlaying(Some(_))))
    );
    open(&mut restarted);
}
