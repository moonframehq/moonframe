//! Per-torrent options and the queue on the real engine, offline: it
//! listens on loopback only, with DHT, local discovery and port mapping
//! off, and its trackers are a closed local port.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use {
    moonframe_libtorrent::{Engine, Move, Queue, Settings, Status, Toggle, available},
    std::{env, fs, path::Path, thread, time::Duration},
};

fn settings(state: &Path, queue: Queue) -> Settings {
    Settings {
        listen_interfaces: "127.0.0.1:0".to_owned(),
        outgoing_interfaces: String::new(),
        fingerprint: "-RT0100-".to_owned(),
        user_agent: "Riptide/test".to_owned(),
        dht: false,
        lsd: false,
        upnp: false,
        natpmp: false,
        download_limit: 0,
        upload_limit: 0,
        state_dir: state.display().to_string(),
        proxy_host: String::new(),
        proxy_port: 0,
        tuning: Vec::new(),
        queue,
    }
}

/// A one-file v1 torrent of `data`, bencoded by hand.
fn torrent(name: &str, data: &[u8]) -> Vec<u8> {
    use sha1_smol::Sha1;
    let piece = 16 * 1024;
    let mut pieces = Vec::new();
    for chunk in data.chunks(piece) {
        pieces.extend_from_slice(&Sha1::from(chunk).digest().bytes());
    }
    let mut out = format!(
        "d8:announce27:http://127.0.0.1:9/announce4:infod6:lengthi{}e4:name{}:{name}12:piece lengthi{piece}e6:pieces{}:",
        data.len(),
        name.len(),
        pieces.len()
    )
    .into_bytes();
    out.extend_from_slice(&pieces);
    out.extend_from_slice(b"ee");
    out
}

fn status(engine: &Engine, hash: &str) -> Option<Status> {
    engine.statuses().into_iter().find(|s| s.hash == hash)
}

fn wait_for(engine: &mut Engine, mut done: impl FnMut(&Engine) -> bool) -> bool {
    for _ in 0..100 {
        engine.poll();
        if done(engine) {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn options_switch_and_the_queue_keeps_its_order_across_a_restart() {
    if !available() {
        eprintln!("no libtorrent in this build: skipped");
        return;
    }
    let root = env::temp_dir().join(format!("riptide-options-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let (data, state) = (root.join("data"), root.join("state"));
    fs::create_dir_all(&data).unwrap();
    let queue = Queue {
        enabled: true,
        downloads: 1,
        seeds: 5,
        total: 5,
        ..Queue::default()
    };
    let save = data.display().to_string();
    let mut engine = Engine::start(&settings(&state, queue.clone()), false).unwrap();

    // Two downloads (their files are nowhere) and one seed.
    let first = engine
        .add_torrent(
            &torrent("first.bin", &[1; 40_000]),
            &save,
            false,
            false,
            false,
        )
        .unwrap();
    let second = engine
        .add_torrent(
            &torrent("second.bin", &[2; 40_000]),
            &save,
            false,
            false,
            false,
        )
        .unwrap();
    let content: Vec<u8> = (0..50_000u32).map(|i| (i % 251) as u8).collect();
    fs::write(data.join("seed.bin"), &content).unwrap();
    let seed = engine
        .add_torrent(&torrent("seed.bin", &content), &save, false, true, false)
        .unwrap();
    assert!(wait_for(&mut engine, |e| {
        [&first, &second].iter().all(|h| {
            status(e, h).is_some_and(|s| s.options.queue_position >= 0 && s.options.auto_managed)
        }) && status(e, &seed).is_some_and(|s| s.progress >= 1.0)
    }));
    let place = |e: &Engine, h: &str| status(e, h).unwrap().options.queue_position;
    assert_eq!((place(&engine, &first), place(&engine, &second)), (0, 1));
    assert_eq!(place(&engine, &seed), -1, "a seed is not queued");
    assert!(!engine.queue_move(&seed, Move::Top));

    // To the top, then the order holds across a restart.
    assert!(engine.queue_move(&second, Move::Top));
    assert!(wait_for(&mut engine, |e| place(e, &second) == 0));
    assert_eq!(place(&engine, &first), 1);

    // The switches, each read back from libtorrent.
    assert!(engine.set_option(&first, Toggle::Sequential, true));
    assert!(engine.set_option(&seed, Toggle::SuperSeeding, true));
    assert!(engine.set_option(&first, Toggle::ForceStart, true));
    assert!(engine.set_limits(&first, 50_000, 100_000));
    assert!(engine.set_first_last(&first, true));
    assert!(engine.set_first_last(&first, false));
    assert!(!engine.set_limits("00", 1, 1));
    assert!(wait_for(&mut engine, |e| {
        let (f, s) = (status(e, &first).unwrap(), status(e, &seed).unwrap());
        f.options.sequential && !f.options.auto_managed && !f.paused && s.options.super_seeding
    }));
    #[allow(clippy::drop_non_drop)] // the stub build's engine holds nothing
    drop(engine);
    // The order is saved beside the resume data, which does not hold it.
    let saved = fs::read_to_string(state.join("queue")).unwrap();
    assert_eq!(saved.lines().collect::<Vec<_>>(), [&second, &first]);

    let mut engine = Engine::start(&settings(&state, queue), false).unwrap();
    assert!(
        wait_for(&mut engine, |e| e.statuses().len() == 3),
        "{:?}",
        engine.statuses()
    );
    assert!(wait_for(&mut engine, |e| {
        status(e, &second).is_some_and(|s| s.options.queue_position == 0)
            && status(e, &first).is_some_and(|s| s.options.queue_position == 1)
    }));
    let (f, s) = (
        status(&engine, &first).unwrap(),
        status(&engine, &seed).unwrap(),
    );
    assert!(f.options.sequential, "kept in its resume data");
    assert!(!f.options.auto_managed, "still forced");
    assert!(s.options.super_seeding);
    #[allow(clippy::drop_non_drop)] // the stub build's engine holds nothing
    drop(engine);
    let _ = fs::remove_dir_all(&root);
}
