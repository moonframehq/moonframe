//! The clip editor through real instance routing: what it asks the `media`
//! provider as the user cuts by hand, and as the agent changes its props.

use super::*;

const EDITOR: &str = "shell/clip-editor#one";
const ONE: &str = r#"clip_editor { id = "one", path = "/a.mp4", title = "A" }"#;

fn map(fields: &[(&str, Data)]) -> Data {
    Data::map(
        fields
            .iter()
            .map(|(key, value)| ((*key).to_owned(), value.clone())),
    )
}

fn page(body: &str) -> String {
    format!(
        r#"local clip_editor = use "clip-editor"
return mod {{ view = function() return {body} end }}"#
    )
}

/// A window with `body` as its view.
fn fixture(body: &str) -> (tempfile::TempDir, Workspace) {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "main.luau", &page(body));
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let ws = Workspace::open(crate::Roots::new([root, dir.path().to_owned()]), false);
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    (dir, ws)
}

/// The same, with what the provider says of its files.
fn loaded(body: &str) -> (tempfile::TempDir, Workspace) {
    let (dir, mut ws) = fixture(body);
    for (path, seconds) in [("/a.mp4", 12.), ("/b.mp4", 6.)] {
        let still = map(&[
            ("path", path.into()),
            ("at", 0.0.into()),
            ("file", "/still.png".into()),
            ("width", 1280.0.into()),
            ("height", 720.0.into()),
            ("duration", seconds.into()),
        ]);
        say(&mut ws, map(&[("still", still)]));
    }
    ws.take_outbox();
    (dir, ws)
}

/// What the provider is asked for `msg`.
fn say(ws: &mut Workspace, msg: Data) -> Vec<Data> {
    ws.send(EDITOR, EDITOR, msg);
    asked(ws)
}

fn asked(ws: &mut Workspace) -> Vec<Data> {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    let mut out = ws.take_outbox();
    out.retain(|(to, ..)| to == "media");
    out.into_iter().map(|(_, _, msg)| msg).collect()
}

/// The cut asked for last: each shot's file and seconds.
fn shots(sent: &[Data]) -> Vec<(String, f64, Option<f64>)> {
    let cut = sent.iter().rev().find_map(|msg| msg.get("cut")).unwrap();
    let Some(Data::List(shots)) = cut.get("shots") else {
        panic!("{cut:?}");
    };
    let number = |shot: &Data, key: &str| shot.get(key).and_then(Data::as_f64);
    shots
        .iter()
        .map(|shot| {
            let path = shot.get("path").and_then(Data::as_str).unwrap();
            (
                path.to_owned(),
                number(shot, "from").unwrap(),
                number(shot, "to"),
            )
        })
        .collect()
}

fn first<'a>(cut: &'a Data, key: &str) -> Option<&'a Data> {
    let Some(Data::List(list)) = cut.get(key) else {
        return None;
    };
    list.first()
}

fn timeline(view: &str) -> bool {
    view.contains("clip-editor-timeline")
}

fn shown(ws: &Workspace) -> String {
    format!("{:?}", ws.slot(EDITOR).unwrap().view().unwrap())
}

/// The provider plays this editor's cut.
fn plays(ws: &mut Workspace, playhead: f64) {
    let me = say(ws, "save".into())[0]
        .get("cut")
        .unwrap()
        .get("id")
        .cloned();
    say(ws, "stop".into());
    ws.set_host(
        "media",
        map(&[
            ("ready", true.into()),
            ("ring", "mf-media-1-1".into()),
            ("clip", me.unwrap()),
            ("playing", true.into()),
            ("playhead", playhead.into()),
        ]),
    );
}

fn drag(edge: &str, phase: &str, value: f64) -> Data {
    map(&[
        ("trim", true.into()),
        ("edge", edge.into()),
        ("phase", phase.into()),
        ("value", value.into()),
    ])
}

fn edit(ops: &[&[(&str, Data)]]) -> Data {
    let ops = Data::List(ops.iter().map(|op| map(op)).collect());
    map(&[("edit", map(&[("ops", ops), ("label", "Edit".into())]))])
}

#[test]
fn a_video_shows_its_poster_until_it_plays() {
    let (_dir, mut ws) = loaded(ONE);
    ws.set_host(
        "media",
        map(&[("ready", true.into()), ("clip", "other".into())]),
    );
    let view = shown(&ws);
    assert!(
        view.contains("/still.png") && !view.contains("mf-media"),
        "{view}"
    );
    assert!(!timeline(&view), "one clip has no timeline: {view}");
    let sent = say(&mut ws, map(&[("toggle", true.into())]));
    assert_eq!(sent[0].get("cut").unwrap().get("play"), Some(&true.into()));
    plays(&mut ws, 3.);
    assert!(shown(&ws).contains("mf-media-1-1"));
    // While it plays it says it is watched.
    assert_eq!(say(&mut ws, map(&[("alive", true.into())])), [
        "watching".into()
    ]);
}

#[test]
fn an_end_of_the_strip_trims_and_undo_puts_it_back() {
    let (_dir, mut ws) = loaded(ONE);
    // Meanwhile the whole file is open, at that end.
    let sent = say(&mut ws, drag("from", "down", 0.));
    assert_eq!(shots(&sent), [("/a.mp4".into(), 0., None)]);
    let sent = say(&mut ws, drag("from", "move", 2.));
    assert_eq!(
        sent[0].get("cut").unwrap().get("at").and_then(Data::as_f64),
        Some(2.0)
    );
    let sent = say(&mut ws, drag("from", "up", 3.));
    assert_eq!(shots(&sent), [("/a.mp4".into(), 3., None)]);
    // The other end never crosses it.
    say(&mut ws, drag("to", "down", 12.));
    let sent = say(&mut ws, drag("to", "up", 1.));
    assert_eq!(shots(&sent), [("/a.mp4".into(), 3., Some(3.2))]);
    // Each drag is one step.
    assert_eq!(shots(&say(&mut ws, "undo".into())), [(
        "/a.mp4".into(),
        3.,
        None
    )]);
    assert_eq!(shots(&say(&mut ws, "undo".into())), [(
        "/a.mp4".into(),
        0.,
        None
    )]);
    assert_eq!(shots(&say(&mut ws, "redo".into())), [(
        "/a.mp4".into(),
        3.,
        None
    )]);
}

/// The window follows a drag by the end's place among the strip's pieces, so
/// one coming or going would hand it to the other end.
#[test]
fn a_drag_keeps_every_piece_of_the_strip_in_its_place() {
    let (_dir, mut ws) = loaded(ONE);
    let pieces = |ws: &Workspace| -> Vec<String> {
        let view = shown(ws);
        view.match_indices("clip-strip-")
            .map(|(at, name)| {
                let rest = &view[at + name.len()..];
                rest.chars().take_while(char::is_ascii_lowercase).collect()
            })
            .collect()
    };
    let before = pieces(&ws);
    assert!(before.contains(&"line".to_owned()), "{before:?}");
    for (phase, at) in [("down", 0.), ("move", 2.), ("up", 3.)] {
        say(&mut ws, drag("from", phase, at));
        assert_eq!(pieces(&ws), before, "{phase}");
    }
}

#[test]
fn a_cut_in_two_has_a_timeline_whose_gestures_keep_the_shots_together() {
    let (_dir, mut ws) = loaded(ONE);
    let sent = say(&mut ws, map(&[("split", 5.0.into())]));
    assert_eq!(shots(&sent), [
        ("/a.mp4".into(), 0., Some(5.)),
        ("/a.mp4".into(), 5., Some(12.))
    ]);
    assert!(timeline(&shown(&ws)));
    // The second moved before the first, then its end trimmed.
    let sent = say(
        &mut ws,
        edit(&[&[
            ("op", "move".into()),
            ("clip", "c1".into()),
            ("start", 0.0.into()),
        ]]),
    );
    assert_eq!(shots(&sent)[0].1, 5.);
    let sent = say(
        &mut ws,
        edit(&[&[
            ("op", "trim".into()),
            ("clip", "c1".into()),
            ("edge", "end".into()),
            ("to", 4.0.into()),
        ]]),
    );
    assert_eq!(shots(&sent), [
        ("/a.mp4".into(), 5., Some(9.)),
        ("/a.mp4".into(), 0., Some(5.))
    ]);
    // What is selected goes, and never the last one.
    let pick = |id: &str| map(&[("selected", Data::List(vec![id.into()]))]);
    say(&mut ws, pick("c1"));
    assert_eq!(shots(&say(&mut ws, "delete".into())).len(), 1);
    say(&mut ws, pick("s1"));
    assert!(say(&mut ws, "delete".into()).is_empty());
    // A gesture that means nothing here changes nothing.
    assert!(
        say(
            &mut ws,
            edit(&[&[("op", "unmark".into()), ("id", "k".into())]])
        )
        .is_empty()
    );
}

#[test]
fn the_agents_change_replaces_the_users_and_one_undo_takes_it_back() {
    let (dir, mut ws) = loaded(ONE);
    say(&mut ws, drag("from", "down", 0.));
    say(&mut ws, drag("from", "up", 4.));
    // A reload with the same props keeps what the user did.
    ws.reload();
    asked(&mut ws);
    let kept = [("/a.mp4".to_owned(), 4., None)];
    assert_eq!(shots(&say(&mut ws, map(&[("toggle", true.into())]))), kept);
    let cut = r#"clip_editor { id = "one", clips = { { path = "/a.mp4", from = 1, to = 3 }, { path = "/b.mp4" } },
        titles = { { text = "Rent or buy?", at = 0 } }, music = { path = "/song.m4a" } }"#;
    write(dir.path(), "main.luau", &page(cut));
    ws.reload();
    // Drawn with other props, it is measured again, as the host does.
    let view = shown(&ws);
    assert!(
        view.contains("Rent or buy?"),
        "the size asks with the new cut"
    );
    let measured = map(&[
        ("measured", true.into()),
        ("given", "other".into()),
        ("width", 760.0.into()),
        ("height", 640.0.into()),
    ]);
    let sent = say(&mut ws, measured);
    assert_eq!(shots(&sent), [
        ("/a.mp4".into(), 1., Some(3.)),
        ("/b.mp4".into(), 0., None)
    ]);
    let view = shown(&ws);
    assert!(
        view.contains("Rent or buy?") && view.contains("Music"),
        "{view}"
    );
    assert_eq!(shots(&say(&mut ws, "undo".into())), kept);
}

#[test]
fn the_agent_may_change_the_file_or_the_volume_alone() {
    let editor = |path: &str, volume: &str| {
        page(&format!(
            r#"clip_editor {{ id = "one", clips = {{ {{ path = "{path}", from = 1, to = 3 }} }}, music = {{ path = "/song.m4a", volume = {volume} }} }}"#
        ))
    };
    let (dir, mut ws) = loaded(ONE);
    let mut given = 0;
    let mut draw = |path: &str, volume: &str| {
        write(dir.path(), "main.luau", &editor(path, volume));
        ws.reload();
        given += 1;
        let measured = map(&[
            ("measured", true.into()),
            ("given", format!("change {given}").as_str().into()),
            ("width", 760.0.into()),
            ("height", 640.0.into()),
        ]);
        say(&mut ws, measured)
    };
    draw("/a.mp4", "0.3");
    let sent = draw("/b.mp4", "0.3");
    assert_eq!(shots(&sent), [("/b.mp4".into(), 1., Some(3.))]);
    let sent = draw("/b.mp4", "0.8");
    let cut = sent.iter().find_map(|msg| msg.get("cut")).expect("the cut");
    let volume = first(cut, "music").and_then(|music| music.get("volume"));
    assert_eq!(volume.and_then(Data::as_f64), Some(0.8));
}

#[test]
fn a_held_picture_is_the_one_asked_for() {
    let (_dir, mut ws) = loaded(ONE);
    say(&mut ws, map(&[("hold", true.into()), ("at", 5.0.into())]));
    let still = |at: f64, file: &str| {
        let still = map(&[
            ("path", "/a.mp4".into()),
            ("at", at.into()),
            ("file", file.into()),
        ]);
        map(&[("still", still)])
    };
    // The poster asked for before it comes late.
    say(&mut ws, still(0., "/late.png"));
    assert!(!shown(&ws).contains("/late.png"));
    say(&mut ws, still(5., "/held.png"));
    assert!(shown(&ws).contains("/held.png"));
}

#[test]
fn another_editors_movie_is_not_taken_for_this_ones() {
    let (_dir, mut ws) = loaded(ONE);
    let sent = say(&mut ws, "save".into());
    let me = sent[1].get("save").unwrap().get("id").unwrap().clone();
    let mut exporting = |id: Data, state: &str| {
        let export = map(&[
            ("id", id),
            ("state", state.into()),
            ("progress", 0.4.into()),
        ]);
        ws.set_host("media", map(&[("ready", true.into()), ("export", export)]));
        shown(&ws)
    };
    assert!(exporting(me.clone(), "running").contains("Saving… 40%"));
    assert!(exporting(me, "done").contains("Saved in Movies"));
    let view = exporting("other".into(), "running");
    assert!(
        view.contains("Another video is being saved") && !view.contains("Saving…"),
        "{view}"
    );
    assert!(!exporting("other".into(), "done").contains("Saved in Movies"));
}

#[test]
fn a_note_names_the_moment_in_the_file_and_the_place() {
    let (_dir, mut ws) = loaded(ONE);
    say(&mut ws, drag("from", "down", 0.));
    say(&mut ws, drag("from", "up", 2.));
    let sent = say(&mut ws, map(&[("hold", true.into()), ("at", 5.0.into())]));
    assert_eq!(sent[0], "pause".into());
    assert_eq!(
        sent[1]
            .get("still")
            .unwrap()
            .get("at")
            .and_then(Data::as_f64),
        Some(7.0)
    );
    for (phase, x, y) in [("down", 0.5, 0.5), ("move", 0.6, 0.6), ("up", 0.7, 0.75)] {
        let at = [
            ("draw", true.into()),
            ("phase", phase.into()),
            ("x", x.into()),
            ("y", y.into()),
        ];
        say(&mut ws, map(&at));
    }
    say(
        &mut ws,
        map(&[("typed", true.into()), ("value", "Too fast".into())]),
    );
    // As Return sends it.
    say(
        &mut ws,
        map(&[("msg", "add".into()), ("value", "Too fast".into())]),
    );
    let view = shown(&ws);
    assert!(
        view.contains(
            "At 0:05 (0:07 in /a.mp4), circled 50% to 70% across and 50% to 75% down: Too fast"
        ),
        "{view}"
    );
}

#[test]
fn saving_opens_this_cut_and_names_the_file() {
    let (_dir, mut ws) = loaded(ONE);
    let sent = say(&mut ws, "save".into());
    assert!(sent[0].get("cut").is_some(), "{sent:?}");
    assert_eq!(sent[1].get("save").unwrap().get("name"), Some(&"A".into()));
    assert!(shown(&ws).contains("Saving"));
    let refused = map(&[("media", map(&[("error", "no room".into())]))]);
    say(&mut ws, refused);
    let view = shown(&ws);
    assert!(
        view.contains("no room") && view.contains("Save video"),
        "{view}"
    );
}

#[test]
fn a_locked_track_keeps_what_it_has() {
    let (_dir, mut ws) = loaded(
        r#"clip_editor { id = "one", clips = { { path = "/a.mp4" }, { path = "/b.mp4" } }, titles = { { text = "Hello", at = 0 } } }"#,
    );
    let lock = |track: &str, locked: bool| {
        edit(&[&[
            ("op", "set_track".into()),
            ("track", track.into()),
            ("props", map(&[("locked", locked.into())])),
        ]])
    };
    let pick = |id: &str| map(&[("selected", Data::List(vec![id.into()]))]);
    say(&mut ws, lock("V1", true));
    say(&mut ws, pick("s1"));
    assert!(say(&mut ws, "delete".into()).is_empty());
    assert!(say(&mut ws, map(&[("split", 5.0.into())])).is_empty());
    for op in ["remove", "move", "trim", "split"] {
        let gesture = [
            ("op", op.into()),
            ("clip", "s1".into()),
            ("edge", "end".into()),
            ("start", 15.0.into()),
            ("to", 4.0.into()),
            ("at", 4.0.into()),
        ];
        assert!(say(&mut ws, edit(&[&gesture])).is_empty(), "{op}");
    }
    // The titles are not locked.
    say(&mut ws, pick("t1"));
    assert!(!say(&mut ws, "delete".into()).is_empty());
    say(&mut ws, lock("V1", false));
    say(&mut ws, pick("s1"));
    assert_eq!(shots(&say(&mut ws, "delete".into())).len(), 1);
}

#[test]
fn space_plays_this_editors_cut() {
    let (_dir, mut ws) = loaded(ONE);
    let sent = say(&mut ws, map(&[("play", true.into())]));
    let cut = sent[0].get("cut").expect("its own cut");
    assert_eq!(cut.get("play"), Some(&"toggle".into()));
}

/// The provider says FFmpeg is missing, and what installs it.
fn lacks(ws: &mut Workspace, command: &str, homebrew: bool) {
    let install = map(&[("command", command.into()), ("homebrew", homebrew.into())]);
    ws.set_host(
        "media",
        map(&[
            ("ready", false.into()),
            ("state", "missing".into()),
            ("install", install),
        ]),
    );
}

#[test]
fn a_missing_ffmpeg_is_installed_by_the_user_with_a_typed_command() {
    let (_dir, mut ws) = fixture(ONE);
    let shell = |event: &str, status: f64, homebrew: bool| {
        map(&[
            ("shell", true.into()),
            ("event", event.into()),
            ("status", status.into()),
            ("homebrew", homebrew.into()),
        ])
    };
    lacks(&mut ws, "install-homebrew", true);
    ws.take_outbox();
    let view = shown(&ws);
    assert!(
        view.contains("Videos need FFmpeg") && !view.contains("Terminal"),
        "{view}"
    );
    // Opening it only types: nothing is asked of the provider.
    assert!(say(&mut ws, "install".into()).is_empty());
    let view = shown(&ws);
    assert!(
        view.contains(r#"draft: Some("install-homebrew")"#),
        "{view}"
    );
    assert!(view.contains("Step 1 of 2"), "{view}");
    assert!(say(&mut ws, shell("started", 0., true)).is_empty());
    assert_eq!(say(&mut ws, shell("finished", 0., true)), [Data::from(
        "again"
    )]);
    // Then FFmpeg, in a shell of its own.
    lacks(&mut ws, "brew install ffmpeg@7", false);
    let view = shown(&ws);
    assert!(
        view.contains(r#"draft: Some("brew install ffmpeg@7")"#),
        "{view}"
    );
    assert!(view.contains(r#"id: "ffmpeg-2""#), "{view}");
    // One that fails says so, and opens with the command typed afresh.
    say(&mut ws, shell("started", 0., false));
    assert!(say(&mut ws, shell("finished", 1., false)).is_empty());
    assert!(shown(&ws).contains("It didn't work"));
    assert_eq!(say(&mut ws, "installed".into()), [Data::from("again")]);
    say(&mut ws, "install".into());
    assert!(shown(&ws).contains(r#"id: "ffmpeg-3""#));
    say(&mut ws, shell("started", 0., false));
    assert_eq!(say(&mut ws, shell("finished", 0., false)), [Data::from(
        "again"
    )]);
    plays(&mut ws, 1.);
    assert!(!shown(&ws).contains("ffmpeg-3"));
}

#[test]
fn a_draft_never_presses_return() {
    let long = "x".repeat(501);
    for (draft, taken) in [
        ("brew install ffmpeg@7", true),
        ("ls\\n", false),
        ("ls\\r", false),
        ("ls\\27[A", false),
        ("ls \\u{202e}fdp", false),
        ("ls\\u{200b}", false),
        ("  ", false),
        (long.as_str(), false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "main.luau",
            &format!(
                r#"return mod {{ view = function() return ui.terminal {{ id = "a", draft = "{draft}" }} end }}"#
            ),
        );
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
        let ws = Workspace::open(crate::Roots::new([root, dir.path().to_owned()]), false);
        let refused = format!("{:?}", ws.problems()).contains("a draft is one line");
        assert_eq!(!refused, taken, "{draft}: {:?}", ws.problems());
    }
}

const SONG: &str = r#"clip_editor { id = "one", path = "/a.mp4", music = { path = "/song.m4a" } }"#;

#[test]
fn music_stays_where_it_is_put_and_cut() {
    let (_dir, mut ws) = loaded(SONG);
    let heard = |sent: &[Data]| -> Vec<(f64, f64, Option<f64>)> {
        let cut = sent.iter().rev().find_map(|msg| msg.get("cut")).unwrap();
        let Some(Data::List(pieces)) = cut.get("music") else {
            panic!("{cut:?}");
        };
        let number = |piece: &Data, key: &str| piece.get(key).and_then(Data::as_f64);
        pieces
            .iter()
            .map(|piece| {
                let at = number(piece, "at").unwrap();
                (at, number(piece, "from").unwrap(), number(piece, "length"))
            })
            .collect()
    };
    let song = ("clip", Data::from("m1"));
    let moved = edit(&[&[("op", "move".into()), song.clone(), ("start", 2.0.into())]]);
    assert_eq!(heard(&say(&mut ws, moved)), [(2., 0., None)]);
    let trim = |edge: &str, to: f64| {
        edit(&[&[
            ("op", "trim".into()),
            song.clone(),
            ("edge", edge.into()),
            ("to", to.into()),
        ]])
    };
    assert_eq!(heard(&say(&mut ws, trim("start", 3.))), [(
        3.,
        1.,
        Some(9.)
    )]);
    assert_eq!(heard(&say(&mut ws, trim("end", 9.))), [(3., 1., Some(6.))]);
    // Its file begins there.
    assert_eq!(heard(&say(&mut ws, trim("start", 0.))), [(
        2.,
        0.,
        Some(7.)
    )]);
    let split = edit(&[&[("op", "split".into()), song.clone(), ("at", 5.0.into())]]);
    let two = [(2., 0., Some(3.)), (5., 3., Some(4.))];
    assert_eq!(heard(&say(&mut ws, split)), two);
    let remove = edit(&[&[("op", "remove".into()), song]]);
    assert_eq!(heard(&say(&mut ws, remove)), [(5., 3., Some(4.))]);
    assert_eq!(heard(&say(&mut ws, "undo".into())), two);
    // Cut in two before it had a length, a piece moved lasts as long.
    let (_dir, mut ws) = loaded(SONG);
    let song = ("clip", Data::from("m1"));
    let split = edit(&[&[("op", "split".into()), song, ("at", 5.0.into())]]);
    say(&mut ws, split);
    let rest = ("clip", Data::from("c1"));
    let moved = edit(&[&[("op", "move".into()), rest, ("start", 2.0.into())]]);
    let two = [(0., 0., Some(5.)), (2., 5., Some(7.))];
    assert_eq!(heard(&say(&mut ws, moved)), two);
}

#[test]
fn a_note_opens_the_frame_it_was_made_on() {
    let (_dir, mut ws) = loaded(ONE);
    say(&mut ws, map(&[("hold", true.into()), ("at", 5.0.into())]));
    let typed = map(&[("typed", true.into()), ("value", "Larger".into())]);
    say(&mut ws, typed);
    say(&mut ws, "add".into());
    assert!(shown(&ws).contains("0:05"));
    // Two seconds less before it: the same frame plays at 0:03.
    say(&mut ws, drag("from", "down", 0.));
    say(&mut ws, drag("from", "up", 2.));
    assert!(shown(&ws).contains("- At 0:03 (0:05 in /a.mp4): Larger"));
    let look = map(&[("look", 1.0.into())]);
    let frame = |sent: &[Data]| {
        let still = sent.iter().find_map(|msg| msg.get("still")).unwrap();
        still.get("at").and_then(Data::as_f64)
    };
    assert_eq!(frame(&say(&mut ws, look.clone())), Some(5.));
    say(&mut ws, "watch".into());
    // Cut out of the video, it is still the frame of the note.
    say(&mut ws, drag("from", "down", 2.));
    say(&mut ws, drag("from", "up", 8.));
    assert_eq!(frame(&say(&mut ws, look)), Some(5.));
}

#[test]
fn it_goes_on_from_where_another_video_took_the_player() {
    let (_dir, mut ws) = loaded(ONE);
    plays(&mut ws, 5.);
    // What the video says each second carries where it plays.
    let view = shown(&ws);
    let stats = view.split("stats: ").nth(1).unwrap_or_default();
    let stats = stats.split('}').next().unwrap_or_default();
    assert!(stats.contains("alive") && stats.contains("5"), "{stats}");
    say(&mut ws, map(&[("alive", true.into()), ("at", 5.0.into())]));
    ws.set_host(
        "media",
        map(&[("ready", true.into()), ("clip", "b".into())]),
    );
    let sent = say(&mut ws, map(&[("toggle", true.into())]));
    let cut = sent.iter().find_map(|msg| msg.get("cut")).unwrap();
    assert_eq!(cut.get("from").and_then(Data::as_f64), Some(5.));
}

#[test]
fn a_file_the_user_never_gave_is_theirs_to_pick() {
    let (_dir, mut ws) = loaded(SONG);
    let ask = |path: &str| {
        let ask = Data::List(vec![path.into()]);
        map(&[("media", map(&[("ask", ask)]))])
    };
    say(&mut ws, ask("/a.mp4"));
    let view = shown(&ws);
    assert!(view.contains("Open “a.mp4”?"), "{view}");
    ws.send(EDITOR, EDITOR, "choose".into());
    let requests = format!("{:?}", ws.take_requests());
    assert!(requests.contains("Pick"), "{requests}");
    // The system's panel answers; cancelled, it goes on asking.
    let chose = |fields: &[(&str, Data)]| {
        let mut said = map(fields);
        if let Data::Map(said) = &mut said {
            said.insert("chose".into(), "/a.mp4".into());
        }
        said
    };
    say(&mut ws, chose(&[("cancelled", true.into())]));
    assert!(shown(&ws).contains("Open “a.mp4”?"));
    let picked = Data::List(vec!["/real/a.mp4".into()]);
    let sent = say(&mut ws, chose(&[("paths", picked)]));
    let probed = sent.iter().find_map(|msg| msg.get("probe"));
    let both = Data::List(vec!["/real/a.mp4".into(), "/song.m4a".into()]);
    assert_eq!(probed, Some(&both));
    // The cut it was missing from is sent again.
    assert_eq!(shots(&sent), [("/real/a.mp4".to_owned(), 0., None)]);
    assert!(!shown(&ws).contains("Open “"));
    say(&mut ws, ask("/song.m4a"));
    assert!(shown(&ws).contains("Open “song.m4a”?"));
}

#[test]
fn review_controls_step_frames_change_rate_loop_and_mute() {
    let (_dir, mut ws) =
        loaded(r#"clip_editor { id = "one", path = "/a.mp4", title = "Cut 05", review = true }"#);
    plays(&mut ws, 2.0);
    ws.set_host(
        "media",
        map(&[
            ("ready", true.into()),
            ("ring", "mf-media-1-1".into()),
            (
                "clip",
                ws.slot(EDITOR)
                    .unwrap()
                    .state()
                    .unwrap()
                    .unwrap()
                    .get("me")
                    .unwrap()
                    .clone(),
            ),
            ("playing", false.into()),
            ("playhead", 2.0.into()),
            ("fps", 24.0.into()),
            ("frame", Data::Integer(48)),
            ("rate", 1.0.into()),
        ]),
    );
    let view = shown(&ws);
    assert!(view.contains("24 fps · Frame 48"), "{view}");
    assert!(view.contains("0:02:00 / 0:12:00"), "{view}");
    assert!(view.contains("Comment"), "{view}");

    let sent = say(
        &mut ws,
        map(&[
            ("step", 1.0.into()),
            ("at", 2.0.into()),
            ("fps", 24.0.into()),
        ]),
    );
    assert_eq!(sent, [map(&[("step", Data::Integer(1))])]);

    let sent = say(&mut ws, map(&[("set_rate", 1.5.into())]));
    assert_eq!(sent, [map(&[("rate", 1.5.into())])]);

    let back = say(
        &mut ws,
        map(&[
            ("step", (-1.0).into()),
            ("at", 2.0.into()),
            ("fps", 24.0.into()),
        ]),
    );
    assert_eq!(back, [map(&[("step", Data::Integer(-1))])]);

    let sent = say(&mut ws, "toggle-mute".into());
    assert_eq!(sent, [map(&[("volume", Data::Integer(0))])]);
    let sent = say(&mut ws, "toggle-mute".into());
    assert_eq!(sent, [map(&[("volume", Data::Integer(1))])]);

    assert!(say(&mut ws, map(&[("mark_in", 2.0.into())])).is_empty());
    let sent = say(&mut ws, map(&[("mark_out", 6.0.into())]));
    let loop_range = sent[0].get("loop").expect("loop set");
    assert_eq!(loop_range.get("from").and_then(Data::as_f64), Some(2.0));
    assert_eq!(loop_range.get("to").and_then(Data::as_f64), Some(6.0));
    let sent = say(&mut ws, "clear-loop".into());
    assert_eq!(sent, [map(&[("loop", false.into())])]);

    // While another editor owns the player, global controls do not leak and step seeks without double-stepping.
    assert!(
        say(
            &mut ws,
            map(&[("set_rate", 2.0.into()), ("active", false.into())])
        )
        .is_empty()
    );
    assert!(
        say(
            &mut ws,
            map(&[("toggle_mute", true.into()), ("active", false.into())])
        )
        .is_empty()
    );
    // Starting playback after unmuting while inactive restores full volume, rate, and loop.
    assert!(
        say(
            &mut ws,
            map(&[("toggle_mute", true.into()), ("active", false.into())])
        )
        .is_empty()
    );
    let resumed = say(&mut ws, map(&[("toggle", true.into())]));
    assert!(resumed.contains(&map(&[("volume", Data::Integer(1))])));
    assert!(
        resumed
            .iter()
            .any(|m| m.get("rate").and_then(Data::as_f64) == Some(2.0))
    );
    assert!(resumed.contains(&map(&[("loop", false.into())])));
    let inactive_step = say(
        &mut ws,
        map(&[
            ("step", 1.0.into()),
            ("at", 2.0.into()),
            ("fps", 24.0.into()),
            ("active", false.into()),
        ]),
    );
    assert!(
        inactive_step
            .iter()
            .any(|m| m.get("cut").and_then(|c| c.get("play")) == Some(&false.into()))
    );
    assert!(inactive_step.iter().all(|m| m.get("step").is_none()));
}

#[test]
fn markers_seek_and_emit_on_moment_and_on_comment_to_parent() {
    let dir = tempfile::tempdir().unwrap();
    let source = r#"local clip_editor = use "clip-editor"
return mod {
    init = function() return { moments = {}, comments = {} } end,
    update = function(state, msg)
        if type(msg) ~= "table" then return end
        if msg.moment then
            table.insert(state.moments, msg)
        elseif msg.comment then
            table.insert(state.comments, msg)
        end
    end,
    view = function()
        return clip_editor {
            id = "one",
            path = "/a.mp4",
            title = "JD Film",
            review = true,
            markers = {
                { id = "b1", label = "B01 - Intro", from = 1.0, to = 4.0 },
                { id = "b2", label = "B02 - The embrace", from = 5.0, to = 9.0 },
            },
            on_moment = { moment = true },
            on_comment = { comment = true },
        }
    end,
}"#;
    write(dir.path(), "main.luau", source);
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../app");
    let mut ws = Workspace::open(crate::Roots::new([root, dir.path().to_owned()]), false);
    let still = map(&[
        ("path", "/a.mp4".into()),
        ("at", 0.0.into()),
        ("file", "/still.png".into()),
        ("width", 1280.0.into()),
        ("height", 720.0.into()),
        ("duration", 12.0.into()),
    ]);
    say(&mut ws, map(&[("still", still)]));
    ws.take_outbox();

    let sent = say(
        &mut ws,
        map(&[("pick_marker", "b2".into()), ("fps", 24.0.into())]),
    );
    assert_eq!(
        sent[0]
            .get("cut")
            .and_then(|c| c.get("at"))
            .and_then(Data::as_f64),
        Some(5.0)
    );
    assert!(shown(&ws).contains("B02 - The embrace"));

    let shell_state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    let Some(Data::List(moments)) = shell_state.get("moments") else {
        panic!("expected moments: {shell_state:?}");
    };
    assert_eq!(moments.len(), 1);
    assert_eq!(moments[0].get("at").and_then(Data::as_f64), Some(5.0));
    assert_eq!(moments[0].get("frame").and_then(Data::as_f64), Some(120.0));
    assert_eq!(
        moments[0].get("timecode").and_then(Data::as_str),
        Some("0:05:00")
    );
    assert_eq!(
        moments[0]
            .get("marker")
            .and_then(|m| m.get("id"))
            .and_then(Data::as_str),
        Some("b2")
    );

    // Add a frame note at the current beat and verify `on_comment` reaches parent.
    say(
        &mut ws,
        map(&[
            ("hold", true.into()),
            ("at", 5.0.into()),
            ("fps", 24.0.into()),
        ]),
    );
    say(
        &mut ws,
        map(&[(
            "still",
            map(&[
                ("path", "/a.mp4".into()),
                ("at", 5.0.into()),
                ("file", "/held.png".into()),
            ]),
        )]),
    );
    say(
        &mut ws,
        map(&[
            ("typed", true.into()),
            ("value", "Hold 6 frames longer".into()),
        ]),
    );
    say(&mut ws, "add".into());

    let shell_state = ws.slot(SHELL).unwrap().state().unwrap().unwrap();
    let Some(Data::List(comments)) = shell_state.get("comments") else {
        panic!("expected comments: {shell_state:?}");
    };
    assert_eq!(comments.len(), 1);
    assert_eq!(
        comments[0].get("note").and_then(Data::as_str),
        Some("Hold 6 frames longer")
    );
    assert_eq!(
        comments[0].get("still").and_then(Data::as_str),
        Some("/held.png")
    );
    assert_eq!(
        comments[0]
            .get("marker")
            .and_then(|m| m.get("label"))
            .and_then(Data::as_str),
        Some("B02 - The embrace")
    );
}

#[test]
fn compare_renders_synchronized_still_beside_active_video() {
    let (_dir, mut ws) = loaded(
        r#"clip_editor { id = "one", path = "/a.mp4", title = "Cut 05", review = true, compare = { label = "Cut 04", path = "/b.mp4" } }"#,
    );
    let sent = say(
        &mut ws,
        map(&[("toggle_compare", true.into()), ("at", 3.0.into())]),
    );
    let req = sent
        .iter()
        .find_map(|m| m.get("still"))
        .expect("compare still requested");
    assert_eq!(req.get("path").and_then(Data::as_str), Some("/b.mp4"));
    assert_eq!(req.get("at").and_then(Data::as_f64), Some(3.0));

    say(
        &mut ws,
        map(&[(
            "still",
            map(&[
                ("path", "/b.mp4".into()),
                ("at", 3.0.into()),
                ("file", "/comp.png".into()),
            ]),
        )]),
    );
    let view = shown(&ws);
    assert!(
        view.contains("/comp.png") && view.contains("Cut 04") && view.contains("Cut 05"),
        "{view}"
    );
    // Seeking while comparing refreshes the comparison still at the new timestamp.
    let sent = say(&mut ws, map(&[("seek", 7.0.into())]));
    let req = sent
        .iter()
        .find_map(|m| m.get("still"))
        .expect("compare still refreshed on seek");
    assert_eq!(req.get("path").and_then(Data::as_str), Some("/b.mp4"));
    assert_eq!(req.get("at").and_then(Data::as_f64), Some(7.0));
}
