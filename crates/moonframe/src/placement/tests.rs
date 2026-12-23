use {super::*, moonframe_core::SMALLEST_WINDOW};

fn frame(x: f32, y: f32, width: f32, height: f32) -> Frame {
    Frame {
        x,
        y,
        width,
        height,
    }
}

const SCREEN: Frame = Frame {
    x: 0.,
    y: 25.,
    width: 1440.,
    height: 875.,
};

#[test]
fn a_frame_on_the_screen_reopens_where_it_was() {
    let kept = frame(100., 80., 1200., 760.);
    assert_eq!(fit(kept, SCREEN, SMALLEST_WINDOW), Some(kept));
    // Exactly the screen.
    assert_eq!(fit(SCREEN, SCREEN, SMALLEST_WINDOW), Some(SCREEN));
}

#[test]
fn a_frame_partly_off_the_screen_is_moved_onto_it() {
    // Hanging off the right and the bottom.
    assert_eq!(
        fit(frame(1000., 600., 800., 500.), SCREEN, SMALLEST_WINDOW),
        Some(frame(640., 400., 800., 500.))
    );
    // Hanging off the left, its title bar under the menu bar.
    assert_eq!(
        fit(frame(-300., 10., 800., 500.), SCREEN, SMALLEST_WINDOW),
        Some(frame(0., 25., 800., 500.))
    );
}

#[test]
fn a_frame_larger_than_the_screen_shrinks_to_it() {
    // Kept on a larger screen, reopened on a laptop's.
    assert_eq!(
        fit(frame(200., 100., 2400., 1300.), SCREEN, SMALLEST_WINDOW),
        Some(SCREEN)
    );
}

#[test]
fn a_frame_off_the_screen_comes_back_onto_it() {
    // Far to the right, past a screen that is gone.
    assert_eq!(
        fit(frame(1600., 100., 1200., 800.), SCREEN, SMALLEST_WINDOW),
        Some(frame(240., 100., 1200., 800.))
    );
    // Only a sliver left on the screen; below it.
    assert_eq!(
        fit(frame(1400., 100., 1200., 800.), SCREEN, SMALLEST_WINDOW),
        Some(frame(240., 100., 1200., 800.))
    );
    assert_eq!(
        fit(frame(100., 890., 800., 500.), SCREEN, SMALLEST_WINDOW),
        Some(frame(100., 400., 800., 500.))
    );
    // Never smaller than the window's smallest, where the screen has room.
    assert_eq!(
        fit(frame(100., 100., 300., 200.), SCREEN, SMALLEST_WINDOW),
        Some(frame(100., 100., SMALLEST_WINDOW.0, SMALLEST_WINDOW.1))
    );
    // Not a frame.
    assert_eq!(
        fit(frame(f32::NAN, 0., 800., 500.), SCREEN, SMALLEST_WINDOW),
        None
    );
    assert_eq!(
        fit(frame(0., 100., 0., 500.), SCREEN, SMALLEST_WINDOW),
        None
    );
}

#[test]
fn a_screen_away_from_the_origin_keeps_its_frames() {
    let left = frame(-1920., 0., 1920., 1080.);
    assert_eq!(
        fit(frame(-1800., 50., 1000., 700.), left, SMALLEST_WINDOW),
        Some(frame(-1800., 50., 1000., 700.))
    );
    assert_eq!(
        fit(frame(100., 50., 1000., 700.), left, SMALLEST_WINDOW),
        Some(frame(-1000., 50., 1000., 700.))
    );
}

#[test]
fn a_frame_whose_screen_is_gone_goes_to_the_one_it_overlaps_most() {
    let laptop = frame(0., 0., 1440., 900.);
    let right = frame(1440., 0., 2560., 1440.);
    let below = frame(0., 900., 1440., 900.);
    let screens = [laptop, right, below];
    // Mostly on the right-hand screen.
    assert_eq!(nearest(frame(1300., 100., 1000., 700.), &screens), Some(1));
    // Straddling the laptop and the one below it, more below.
    assert_eq!(nearest(frame(100., 700., 800., 600.), &screens), Some(2));
    // On none of them: the caller takes the primary one.
    assert_eq!(nearest(frame(5000., 5000., 800., 600.), &screens), None);
}

#[test]
fn a_frame_is_found_on_the_desktop_from_its_screen() {
    let saved = Saved {
        state: State::Windowed,
        frame: frame(100., 50., 1000., 700.),
        display: Some("gone".to_owned()),
        screen: Some(frame(1440., 0., 2560., 1440.)),
    };
    let desktop = on_desktop(&saved).unwrap();
    if cfg!(target_os = "macos") {
        // A window's frame there is its own screen's: offset by it.
        assert_eq!(desktop, frame(1540., 50., 1000., 700.));
        // Kept before screens were: its place on the desktop is unknown.
        assert_eq!(
            on_desktop(&Saved {
                screen: None,
                ..saved
            }),
            None
        );
    } else {
        assert_eq!(desktop, saved.frame);
    }
}

#[test]
fn the_place_is_written_and_read_back() {
    let saved = Saved {
        state: State::Maximized,
        frame: frame(10., 20., 1280., 820.),
        display: Some("8f2c3e1a-0000-4000-8000-000000000001".to_owned()),
        screen: Some(frame(0., 0., 1440., 900.)),
    };
    let text = serialize(&saved).unwrap();
    assert!(text.contains("\"maximized\""), "{text}");
    assert_eq!(parse(&text).unwrap(), saved);
    // Without a screen's id, as some systems give none.
    let anywhere = Saved {
        display: None,
        screen: None,
        state: State::Windowed,
        ..saved
    };
    let text = serialize(&anywhere).unwrap();
    assert!(
        !text.contains("display") && !text.contains("screen"),
        "{text}"
    );
    assert_eq!(parse(&text).unwrap(), anywhere);
}

#[test]
fn an_unreadable_place_is_none() {
    assert!(parse("").is_err());
    assert!(parse("{\"state\": \"minimized\"}").is_err());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("window.json");
    assert_eq!(load(&path), None, "nothing kept yet");
    std::fs::write(&path, "not json").unwrap();
    assert_eq!(load(&path), None);
    let saved = Saved {
        state: State::Fullscreen,
        frame: frame(0., 0., 900., 600.),
        display: None,
        screen: None,
    };
    write(&path, &saved);
    assert_eq!(load(&path), Some(saved));
    assert!(!path.with_extension("json.tmp").exists());
}

#[test]
fn each_profile_keeps_its_own_place() {
    assert_eq!(file(None).file_name().unwrap(), "window.json");
    assert_eq!(
        file(Some("notes")).file_name().unwrap(),
        "window-notes.json"
    );
    assert_eq!(file(None).parent(), crate::paths::state(None).parent());
}

#[test]
fn a_window_said_maximized_that_does_not_fill_its_screen_is_kept_as_it_is() {
    // Hyprland marks a floating 2045x1122 window maximized on a 2560x1440
    // screen; GPUI reports the full-screen frame it opened at.
    let screen = frame(0., 0., 2560., 1440.).bounds();
    let stale = WindowBounds::Maximized(screen);
    let live = frame(0., 0., 2045., 1122.).bounds();
    assert_eq!(
        kept(stale, true, live, Some((screen, screen))),
        (State::Windowed, live)
    );
    let windowed = WindowBounds::Windowed(screen);
    assert_eq!(
        kept(windowed, true, live, Some((screen, screen))),
        (State::Windowed, live)
    );
}

#[test]
fn a_window_that_fills_its_screen_stays_maximized_or_fullscreen() {
    let whole = frame(0., 0., 2560., 1440.).bounds();
    let visible = frame(0., 30., 2560., 1410.).bounds();
    let restore = frame(200., 150., 1200., 780.).bounds();
    // Compositor gaps leave a maximized window a little short of the screen.
    let live = frame(0., 30., 2520., 1380.).bounds();
    let screens = Some((visible, whole));
    assert_eq!(
        kept(WindowBounds::Maximized(restore), true, live, screens),
        (State::Maximized, restore)
    );
    assert_eq!(
        kept(WindowBounds::Fullscreen(restore), false, whole, screens),
        (State::Fullscreen, restore)
    );
    // Without a screen to compare with, the window is taken at its word.
    assert_eq!(
        kept(WindowBounds::Maximized(restore), true, live, None),
        (State::Maximized, restore)
    );
    let windowed = WindowBounds::Windowed(restore);
    assert_eq!(
        kept(windowed, false, restore, screens),
        (State::Windowed, restore)
    );
}
