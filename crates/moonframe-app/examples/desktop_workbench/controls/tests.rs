#![allow(clippy::unwrap_used)]
use super::*;

fn playing(position: u64) -> TransportStatus {
    TransportStatus {
        playing: true,
        position,
        total: 480_000,
        sample_rate: 48_000,
    }
}

fn mounted() -> (Controls, Data) {
    let mut controls = Controls::default();
    assert!(controls.progress("song", playing(0), false).is_none());
    let grant = Data::map([
        ("action", "mount".into()),
        ("version", 1_i64.into()),
        ("ticket", 1_i64.into()),
        ("op", "song".into()),
    ]);
    let display = controls
        .shell(Origin::default(), &grant)
        .unwrap()
        .unwrap()
        .1;
    (controls, display)
}

fn click(display: &Data, action: &str) -> Data {
    let mut fields = vec![("action", action.into())];
    for key in ["version", "mount", "op", "revision"] {
        fields.push((key, display.get(key).unwrap().clone()));
    }
    match action {
        "seek" => fields.push(("frame", 120_000_i64.into())),
        "hide" | "show" => {
            fields[0].1 = "visibility".into();
            fields.push(("visible", (action == "show").into()));
        },
        _ => {},
    }
    Data::map(fields)
}

fn assert_stale(c: &mut Controls, msg: &Data) {
    assert!(matches!(
        c.request(Origin::default(), VIEW, msg),
        Err(Error::Stale)
    ));
}

#[test]
fn pause_and_seek_survive_queued_position_ticks_once() {
    for (action, expected) in [
        ("pause", TransportCommand::Pause),
        ("seek", TransportCommand::Seek { frame: 120_000 }),
    ] {
        let (mut c, display) = mounted();
        // The UI still displays the original snapshot. The worker has
        // drained several updates into the event queue before the click.
        let mut queued = Vec::new();
        for frame in [480, 960, 1440, 1920] {
            queued.push(c.progress("song", playing(frame), false).unwrap().1);
        }
        let msg = click(&display, action);
        let (command, reply) = c.request(Origin::default(), VIEW, &msg).unwrap();
        assert_eq!(command, Some(expected));
        let current = if action == "seek" {
            assert!(reply.is_none());
            c.progress("song", playing(1920), true).unwrap().1
        } else {
            reply.unwrap().1
        };
        c.progress("song", playing(2400), false).unwrap();
        assert_stale(&mut c, &msg);
        for earlier in queued {
            assert_stale(&mut c, &click(&earlier, "seek"));
        }
        assert!(
            c.request(Origin::default(), VIEW, &click(&current, "seek"))
                .is_ok()
        );
    }
}

#[test]
fn command_expires_on_state_change_hide_reload_close_and_replacement() {
    let (mut c, display) = mounted();
    let stale = click(&display, "seek");
    let paused = TransportStatus {
        playing: false,
        ..playing(480)
    };
    let latest = c.progress("song", paused, false).unwrap().1;
    assert_stale(&mut c, &stale);
    c.request(Origin::default(), VIEW, &click(&latest, "hide"))
        .unwrap();
    assert!(
        c.request(Origin::default(), VIEW, &click(&latest, "resume"))
            .is_err()
    );
    // Even a paused hide/show with no intervening ticks needs fresh authority.
    let shown = c
        .request(Origin::default(), VIEW, &click(&latest, "show"))
        .unwrap()
        .1
        .unwrap()
        .1;
    assert_stale(&mut c, &click(&latest, "resume"));
    let reload = Data::map([
        ("action", "reconnect".into()),
        ("ticket", 1_i64.into()),
        ("op", "song".into()),
        ("generation", 1_i64.into()),
        ("version", 1_i64.into()),
    ]);
    let fresh = c
        .request(Origin::default(), VIEW, &reload)
        .unwrap()
        .1
        .unwrap()
        .1;
    assert_stale(&mut c, &click(&shown, "resume"));
    let close = Data::map([
        ("action", "unmount".into()),
        ("ticket", 1_i64.into()),
        ("op", "song".into()),
    ]);
    c.shell(Origin::default(), &close).unwrap();
    assert_stale(&mut c, &click(&fresh, "resume"));

    let (mut c, display) = mounted();
    assert!(c.progress("replacement", playing(960), false).is_none());
    assert_stale(&mut c, &click(&display, "pause"));
}

#[test]
fn main_player_seek_and_timeline_changes_expire_displayed_clicks() {
    let (mut c, display) = mounted();
    let old = click(&display, "pause");
    c.owner_seek("song", None).unwrap();
    let moved = c.progress("song", playing(192_000), true).unwrap().1;
    assert_stale(&mut c, &old);
    let resized = c
        .progress(
            "song",
            TransportStatus {
                total: 720_000,
                ..playing(193_000)
            },
            false,
        )
        .unwrap()
        .1;
    assert_stale(&mut c, &click(&moved, "pause"));
    let mut future = resized.clone();
    let Data::Map(fields) = &mut future else {
        unreachable!()
    };
    fields.insert("revision".into(), u64::MAX.to_string().into());
    assert_stale(&mut c, &click(&future, "pause"));
    c.owner_command("stop");
    assert_stale(&mut c, &click(&resized, "pause"));
}

#[test]
#[ignore = "CPU time for progress to detached delivery"]
fn detached_progress_bench() {
    use std::{hint::black_box, time::Instant};
    let (mut c, _) = mounted();
    let mut samples = Vec::with_capacity(5000);
    for frame in 1..=5000 {
        let start = Instant::now();
        black_box(c.progress("song", playing(frame), false).unwrap());
        samples.push(start.elapsed());
    }
    let first = samples[0];
    samples.sort_unstable();
    println!(
        "detached progress first {first:?}, p50 {:?}, p95 {:?}, p99 {:?}, misses {}",
        samples[2499],
        samples[4749],
        samples[4949],
        samples.iter().filter(|t| t.as_micros() > 8333).count()
    );
}

fn start_seek(c: &mut Controls, display: &Data, detached: bool) {
    if detached {
        let (cmd, delivery) = c
            .request(Origin::default(), VIEW, &click(display, "seek"))
            .unwrap();
        assert_eq!(cmd, Some(TransportCommand::Seek { frame: 120_000 }));
        assert!(delivery.is_none());
    } else {
        c.owner_seek("song", Some(c.seek_epoch())).unwrap();
    }
}

#[test]
fn queued_relative_seek_cannot_undo_a_forward_seek() {
    for detached in [false, true] {
        let (mut c, display) = mounted();
        let epoch = c.seek_epoch();
        start_seek(&mut c, &display, detached);
        // Ticks already on the socket can even cross the requested frame.
        for frame in [480, 960, 120_000] {
            assert!(c.progress("song", playing(frame), false).is_none());
            assert_stale(&mut c, &click(&display, "seek"));
            assert_eq!(c.owner_seek("song", Some(epoch)), Err(Error::Stale));
        }
        // Hide/Show while the seek is pending can expose that old playhead.
        c.request(Origin::default(), VIEW, &click(&display, "hide"))
            .unwrap();
        let interim = c
            .request(Origin::default(), VIEW, &click(&display, "show"))
            .unwrap()
            .1
            .unwrap()
            .1;
        assert_stale(&mut c, &click(&interim, "seek"));
        let result = c.progress("song", playing(120_020), true).unwrap().1;
        c.progress("song", playing(120_100), false).unwrap();
        assert_stale(&mut c, &click(&display, "seek"));
        assert_stale(&mut c, &click(&interim, "seek"));
        assert_eq!(c.owner_seek("song", Some(epoch)), Err(Error::Stale));
        start_seek(&mut c, &result, !detached);
    }
}

#[test]
fn queued_absolute_seeks_each_need_an_ack_even_at_the_same_position() {
    let (mut c, display) = mounted();
    start_seek(&mut c, &display, true);
    c.owner_seek("song", None).unwrap();
    assert!(c.owner_command("pause").is_none());
    let paused = TransportStatus {
        playing: false,
        ..playing(120_000)
    };
    assert!(c.progress("song", playing(120_000), true).is_none());
    let interim = c.seek_epoch();
    assert!(c.progress("song", paused, false).is_none());
    assert_eq!(c.owner_seek("song", Some(interim)), Err(Error::Stale));
    assert_stale(&mut c, &click(&display, "seek"));
    let result = c.progress("song", paused, true).unwrap().1;
    assert_eq!(c.owner_seek("song", Some(interim)), Err(Error::Stale));
    assert_eq!(word(&result, "state"), Ok("paused"));
    start_seek(&mut c, &result, true);
}

#[test]
fn failed_write_releases_only_its_reservation_and_does_not_revive_old_clicks() {
    let (mut c, display) = mounted();
    start_seek(&mut c, &display, true);
    c.owner_seek("song", None).unwrap();
    assert!(c.seek_write_failed("song").is_none());
    assert_stale(&mut c, &click(&display, "seek"));
    let result = c.progress("song", playing(120_000), true).unwrap().1;
    start_seek(&mut c, &result, true);
    let retry = c.seek_write_failed("song").unwrap().1;
    assert_stale(&mut c, &click(&result, "seek"));
    start_seek(&mut c, &retry, true);
}
