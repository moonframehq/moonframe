//! A generated Simple window, the real component and the native relay protocol.
use {
    super::*,
    crate::{Acting, ViewAct, ViewTree},
};

const WINDOW: &str = "window-1#shown";
const LIBRARY: &str = "window-1#shown/media-library#home";
const PLAYER: &str = "window-1#shown/media-library#home/media-library-player#deck";
const SOURCE: &str = r#"
local library = use "media-library"
return mod {
    init = function() return {} end,
    update = function(state, msg) state.changed = msg end,
    view = function(state)
        return library { id = "home", items = {
            { id = "sea", title = "Sea", artist = "June", album = "North", kind = "track", track = 2, path = if state.changed then "/new.mp3" else "/sea.mp3" },
            { id = "sky", title = "Sky", artist = "June", album = "North", kind = "track", track = 1, path = "/sky.flac" },
            { id = "rain", title = "Rain", kind = "film", genre = "Drama", year = 2026, description = "A long evening", path = "/rain.mp4",
                subtitles = { { label = "English", cues = { { from = 5, to = 7, text = "Good evening." } } } } },
            { id = "two", title = "Second", show = "Dispatch", season = 3, episode = 2, kind = "episode", path = "/two.mkv" },
            { id = "one", title = "First", show = "Dispatch", season = 3, episode = 1, kind = "episode", path = "/one.mkv" },
            { id = "away", title = "Away", kind = "film", remote = true, source = "Archive", path = "/fake.mp4",
              url = "https://invalid.example/video?secret=private", artwork = "https://invalid.example/cover?secret=private" },
        } }
    end,
}
"#;

fn fixture(source: &str) -> tempfile::TempDir {
    let user = tempfile::tempdir().unwrap();
    write(
        user.path(),
        "main.luau",
        r#"return mod { view = function() return ui.mount { "window-1", id = "shown" } end }"#,
    );
    write(user.path(), "mods/window-1/main.luau", source);
    user
}

fn open(user: &Path, memory: &Memory) -> Workspace {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let roots = crate::Roots::profile(
        root.join("app"),
        [root.join("examples/projects")],
        Some(crate::AppLayer {
            path: root.join("apps/simple"),
            keep: Vec::new(),
        }),
        None,
        user.to_owned(),
    );
    let mut ws = Workspace::open_with(roots, false, Some(Box::new(memory.clone())));
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    assert!(media(&mut ws).is_empty());
    ws
}

fn media(ws: &mut Workspace) -> Vec<Data> {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.take_outbox()
        .into_iter()
        .filter(|(to, from, _)| {
            if from != LIBRARY {
                return false;
            }
            assert_eq!(to, "media");
            true
        })
        .map(|(_, _, msg)| msg)
        .collect()
}

fn tree(ws: &Workspace) -> ViewTree {
    assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    ws.view_tree(LIBRARY, &|_| true, &|_, _| None).unwrap()
}

fn click(ws: &mut Workspace, label: &str) {
    let t = tree(ws);
    let node = t
        .nodes
        .iter()
        .find(|node| node.local_message && node.name == label)
        .unwrap_or_else(|| panic!("no {label} in {}", t.lines()));
    let Ok(Acting::Send { owner, action }) =
        ws.view_act(LIBRARY, &|_| true, &node.reference, &ViewAct::Click)
    else {
        panic!("no click for {label}")
    };
    ws.dispatch(&owner, &action);
}

fn cut(ws: &mut Workspace, path: &str, at: f64) -> Data {
    let messages = media(ws);
    let [message] = messages.as_slice() else {
        panic!("{messages:?}")
    };
    let cut = message.get("cut").unwrap();
    let Some(Data::List(shots)) = cut.get("shots") else {
        panic!("{cut:?}")
    };
    assert_eq!(shots, &[Data::map([
        ("path", path.into()),
        ("from", 0.into())
    ])]);
    assert_eq!(cut.get("at").and_then(Data::as_f64), Some(at));
    assert_eq!(cut.get("play"), Some(&true.into()));
    cut.get("id").unwrap().clone()
}

fn publish(ws: &mut Workspace, token: &Data, at: f64, playing: bool) {
    ws.set_host(
        "media",
        Data::map([
            ("open", true.into()),
            ("ready", true.into()),
            ("ring", "mf-media-1-1".into()),
            ("clip", token.clone()),
            ("playhead", at.into()),
            ("duration", 60.into()),
            ("playing", playing.into()),
        ]),
    );
}

#[test]
fn browse_albums_artists_seasons_films_and_search() {
    let dir = fixture(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Albums");
    click(&mut ws, "Open North");
    let text = tree(&ws).lines();
    assert!(
        text.find("Play Sky").unwrap() < text.find("Play Sea").unwrap(),
        "{text}"
    );
    click(&mut ws, "Artists");
    click(&mut ws, "Open June");
    click(&mut ws, "Queue all");
    click(&mut ws, "Seasons");
    click(&mut ws, "Open Dispatch");
    let text = tree(&ws).lines();
    assert!(
        text.find("First").unwrap() < text.find("Second").unwrap(),
        "{text}"
    );
    click(&mut ws, "Films");
    click(&mut ws, "Details for Rain");
    assert!(tree(&ws).lines().contains("A long evening"));
    for (value, expected) in [("[", "No matching titles"), ("DraMA", "Rain")] {
        ws.send(
            LIBRARY,
            LIBRARY,
            Data::map([("search", true.into()), ("value", value.into())]),
        );
        let text = tree(&ws).lines();
        assert!(text.contains(expected) && !text.contains("Away"), "{text}");
    }
    assert!(media(&mut ws).is_empty());
}

#[test]
fn queue_reorder_and_auto_advance_only_our_own_playback() {
    let dir = fixture(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Queue Sea");
    click(&mut ws, "Queue Sky");
    click(&mut ws, "Queue (2)");
    click(&mut ws, "Move up Sky");
    click(&mut ws, "Play queue");
    let token = cut(&mut ws, "/sky.flac", 0.);
    publish(&mut ws, &"elsewhere".into(), 60., false);
    assert!(media(&mut ws).is_empty());
    publish(&mut ws, &token, 55., true);
    click(&mut ws, "Pause");
    assert_eq!(media(&mut ws), ["pause".into()]);
    publish(&mut ws, &token, 60., false);
    let next = cut(&mut ws, "/sea.mp3", 0.);
    assert_ne!(next, token);
    publish(&mut ws, &token, 60., false);
    assert!(media(&mut ws).is_empty());
}

fn state(ws: &Workspace) -> Data {
    ws.slot(LIBRARY).unwrap().state().unwrap().unwrap()
}

fn picked(ws: &mut Workspace, paths: &[&str]) {
    ws.send(
        "app:pick",
        LIBRARY,
        Data::map([
            ("picked", true.into()),
            (
                "paths",
                Data::List(paths.iter().map(|p| Data::from(*p)).collect()),
            ),
        ]),
    );
}

#[test]
fn grants_are_requested_by_the_user_and_replacement_is_local_only() {
    let dir = fixture(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Play Rain");
    cut(&mut ws, "/rain.mp4", 0.);
    ws.send(
        "provider:media",
        LIBRARY,
        Data::map([(
            "media",
            Data::map([("ask", Data::List(vec!["/rain.mp4".into()]))]),
        )]),
    );
    assert!(ws.take_requests().is_empty());
    click(&mut ws, "Choose file…");
    assert!(format!("{:?}", ws.take_requests()).contains("Pick"));
    ws.send(
        "app:pick",
        LIBRARY,
        Data::map([("picked", true.into()), ("cancelled", true.into())]),
    );
    assert!(media(&mut ws).is_empty());
    click(&mut ws, "Choose file…");
    picked(&mut ws, &["/chosen.mp4"]);
    assert!(media(&mut ws).is_empty());
    click(&mut ws, "Play Rain");
    cut(&mut ws, "/chosen.mp4", 0.);
    assert!(!format!("{:?}", state(&ws)).contains("/chosen.mp4"));
}

#[test]
fn metadata_and_untrusted_messages_have_no_authority() {
    let dir = fixture(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    picked(&mut ws, &["/unasked.mp3"]);
    click(&mut ws, "Details for Away");
    let text = tree(&ws).lines();
    assert!(
        text.contains("Metadata only") && !text.contains("Play Away"),
        "{text}"
    );
    click(&mut ws, "Favorite Away");
    ws.send(
        LIBRARY,
        LIBRARY,
        Data::map([("play", "away".into()), ("path", "/other.mp4".into())]),
    );
    let saved = format!("{:?}", state(&ws));
    let view = format!("{:?}", ws.slot(LIBRARY).unwrap().view());
    for secret in [
        "invalid.example",
        "secret=private",
        "/fake.mp4",
        "/unasked.mp3",
        "/other.mp4",
    ] {
        assert!(
            !view.contains(secret) && !saved.contains(secret),
            "{secret}"
        );
    }
    assert!(media(&mut ws).is_empty() && ws.take_requests().is_empty());
    click(&mut ws, "Choose local file…");
    assert!(format!("{:?}", ws.take_requests()).contains("Pick"));
    picked(&mut ws, &[
        "https://invalid.example/test.mp4",
        "/a/../test.mp4",
        "list.m3u8",
    ]);
    assert!(!tree(&ws).lines().contains("Play Away"));
    assert!(media(&mut ws).is_empty());
    // Guard violations are reported on the offending mod.
    for from in [WINDOW, "window-2", "window-1#shown/other#a"] {
        ws.send(from, LIBRARY, Data::map([("play", "rain".into())]));
        ws.send(from, LIBRARY, "import".into());
    }
    assert!(
        ws.problems()
            .iter()
            .any(|(_, error)| error.to_string().contains("guarded"))
    );
    assert!(ws.take_outbox().iter().all(|(_, from, _)| from != LIBRARY));
    assert!(ws.take_requests().is_empty());
}

#[test]
fn picks_are_deduplicated_and_the_queue_favorites_and_position_survive_reopen() {
    let dir = fixture(SOURCE);
    let memory = Memory::default();
    let mut ws = open(dir.path(), &memory);
    click(&mut ws, "Add files");
    picked(&mut ws, &[
        "/mix.WAV",
        "/mix.WAV",
        "/list.m3u8",
        "/demo.mov",
    ]);
    let text = tree(&ws).lines();
    assert_eq!(text.matches("Play mix").count(), 1, "{text}");
    assert!(!text.contains("m3u8"));
    click(&mut ws, "Close details");
    click(&mut ws, "Favorite mix");
    click(&mut ws, "Queue Sky");
    click(&mut ws, "Play mix");
    let token = cut(&mut ws, "/mix.WAV", 0.);
    publish(&mut ws, &token, 12.5, true);
    ws.send(
        PLAYER,
        PLAYER,
        Data::map([("token", token), ("pulse", true.into())]),
    );
    assert_eq!(media(&mut ws), ["watching".into()]);
    ws.flush();
    drop(ws);
    let mut ws = open(dir.path(), &memory);
    click(&mut ws, "Favorites");
    assert!(tree(&ws).lines().contains("Play mix"));
    click(&mut ws, "Resume");
    click(&mut ws, "Details for mix");
    click(&mut ws, "Resume 0:12");
    let token = cut(&mut ws, "/mix.WAV", 12.5);
    publish(&mut ws, &token, 14., true);
    click(&mut ws, "Next");
    cut(&mut ws, "/sky.flac", 0.);
}

#[test]
fn subtitles_follow_the_playhead_and_transport_cannot_control_another_cut() {
    let dir = fixture(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Play Rain");
    let token = cut(&mut ws, "/rain.mp4", 0.);
    // An open cut can be published before the first frame allocates a ring.
    ws.set_host(
        "media",
        Data::map([
            ("open", true.into()),
            ("clip", token.clone()),
            ("playing", true.into()),
            ("duration", 60.into()),
            ("ring", "".into()),
        ]),
    );
    assert!(!tree(&ws).lines().contains("Browse"));
    publish(&mut ws, &token, 5., true);
    click(&mut ws, "Browse");
    assert!(tree(&ws).lines().contains("Play Sea"));
    click(&mut ws, "Watch");
    click(&mut ws, "Subtitles · Off");
    assert!(tree(&ws).lines().contains("Good evening."));
    publish(&mut ws, &token, 7., true);
    assert!(!tree(&ws).lines().contains("Good evening."));
    let control = |ws: &mut Workspace, key| {
        ws.send(
            PLAYER,
            PLAYER,
            Data::map([
                ("token", token.clone()),
                (key, true.into()),
                ("value", 25.into()),
            ]),
        )
    };
    control(&mut ws, "seek");
    control(&mut ws, "volume");
    let messages = media(&mut ws);
    assert_eq!(messages[0].get("seek").and_then(Data::as_f64), Some(25.));
    assert_eq!(messages[1].get("volume").and_then(Data::as_f64), Some(0.25));
    publish(&mut ws, &"editor".into(), 9., true);
    for key in ["seek", "volume", "pulse", "toggle", "done"] {
        control(&mut ws, key);
    }
    click(&mut ws, "Close player");
    assert!(media(&mut ws).is_empty());
}

#[test]
fn refreshed_paths_do_not_redirect_an_already_queued_file() {
    let dir = fixture(SOURCE);
    let mut ws = open(dir.path(), &Memory::default());
    click(&mut ws, "Queue Sea");
    click(&mut ws, "Play Sky");
    let token = cut(&mut ws, "/sky.flac", 0.);
    publish(&mut ws, &token, 1., true);
    ws.send(WINDOW, WINDOW, true.into());
    publish(&mut ws, &token, 60., false);
    assert!(media(&mut ws).is_empty());
    assert!(tree(&ws).lines().contains("Queued files changed"));
    click(&mut ws, "Play Sea");
    cut(&mut ws, "/new.mp3", 0.);
}

const MANY: &str = r#"
local library = use "media-library"
local rows = {}
for i = 1, 500 do
    rows[i] = { id = `item{i}`, title = `Piece {i}`, kind = "track", path = `/audio/{i}.mp3`, artist = `Artist {i%9}` }
end
return mod { view = function() return library {id = "home", items = rows} end }
"#;

#[test]
fn large_catalogue_has_bounded_views_and_no_idle_media_dependency() {
    let dir = fixture(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    let revision = ws.slot(LIBRARY).unwrap().action_revision(LIBRARY);
    for at in 0..20 {
        publish(&mut ws, &"other".into(), f64::from(at), true);
    }
    assert_eq!(ws.slot(LIBRARY).unwrap().action_revision(LIBRARY), revision);
    assert!(tree(&ws).nodes.len() < 240);
    assert!(!tree(&ws).lines().contains("Piece 500"));
    click(&mut ws, "Next page");
    assert!(tree(&ws).lines().contains("Piece 13"));
    ws.send(
        LIBRARY,
        LIBRARY,
        Data::map([("search", true.into()), ("value", "piece 500".into())]),
    );
    assert!(tree(&ws).lines().contains("Play Piece 500"));
    assert!(media(&mut ws).is_empty());
    assert!(!format!("{:?}", state(&ws)).contains("/audio/"));
    click(&mut ws, "Play Piece 500");
    let token = cut(&mut ws, "/audio/500.mp3", 0.);
    let browser = ws.slot(LIBRARY).unwrap().action_revision(LIBRARY);
    for n in 1..=20 {
        publish(&mut ws, &token, f64::from(n) / 20., true);
    }
    assert_eq!(ws.slot(LIBRARY).unwrap().action_revision(LIBRARY), browser);
    assert!(tree(&ws).lines().contains("0:01 / 1:00"));
}

#[test]
#[ignore = "manual release timings for a 500-title library"]
fn library_view_cost() {
    let dir = fixture(MANY);
    let mut ws = open(dir.path(), &Memory::default());
    for phase in ["search", "playhead"] {
        let mut samples = Vec::new();
        let token = if phase == "playhead" {
            click(&mut ws, "Play Piece 1");
            cut(&mut ws, "/audio/1.mp3", 0.)
        } else {
            Data::Nil
        };
        for i in 0..40 {
            let started = std::time::Instant::now();
            if phase == "playhead" {
                publish(&mut ws, &token, i as f64 * 0.05, true);
            } else {
                ws.send(
                    LIBRARY,
                    LIBRARY,
                    Data::map([
                        ("search", true.into()),
                        ("value", ["piece", "piece 2", "piece 29", ""][i % 4].into()),
                    ]),
                );
            }
            samples.push(started.elapsed());
        }
        samples.sort();
        println!(
            "{phase} median {:?}, p95 {:?}",
            samples[samples.len() / 2],
            samples[samples.len() * 95 / 100]
        );
        assert!(ws.problems().is_empty(), "{:?}", ws.problems());
    }
}

#[test]
fn empty_library_imports_named_tracks_and_episodes_without_scanning() {
    let dir = fixture(
        r#"local library = use "media-library"
return mod { view = function() return library { id = "home" } end }"#,
    );
    let mut ws = open(dir.path(), &Memory::default());
    assert!(tree(&ws).lines().contains("Add music or videos"));
    click(&mut ws, "Add files");
    let track = "/June - North - 03 - Sea.mp3";
    let episode = "/Dispatch - S03E01 - First.mkv";
    picked(&mut ws, &[track, episode]);
    click(&mut ws, "Albums");
    click(&mut ws, "Open North");
    click(&mut ws, "Queue all");
    click(&mut ws, "Seasons");
    click(&mut ws, "Open Dispatch");
    click(&mut ws, "Details for First");
    click(&mut ws, "Play next");
    assert!(media(&mut ws).is_empty());
    click(&mut ws, "Queue (2)");
    click(&mut ws, "Play queue");
    cut(&mut ws, episode, 0.);
}
